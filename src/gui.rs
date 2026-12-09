//! Selectable values and explicit copy controls. Native queries and network
//! discovery run on worker threads; rendering only reads their latest results.
mod apps;
mod capture;
mod display_match;
mod machines;
mod net_change;

use crate::{
    config::{Config, ROLE_MAX_CHARS, Tab, clean_role},
    discovery::{self, Discovery, Identity, Ports},
    model::{
        self, Address, Display, DisplayKind, LinkState, Network, Pixels, Rotation, Snapshot,
        duplicates_of, speed_label,
    },
    platform, report,
};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

const ACCENT: egui::Color32 = egui::Color32::from_rgb(77, 171, 247);
const GOOD: egui::Color32 = egui::Color32::from_rgb(96, 210, 156);
const WARNING: egui::Color32 = egui::Color32::from_rgb(255, 193, 92);
const MUTED: egui::Color32 = egui::Color32::from_rgb(156, 166, 180);
const BACKGROUND: egui::Color32 = egui::Color32::from_rgb(20, 24, 30);
const PANEL: egui::Color32 = egui::Color32::from_rgb(27, 32, 40);
const RAISED: egui::Color32 = egui::Color32::from_rgb(34, 40, 50);
const BORDER: egui::Color32 = egui::Color32::from_rgb(57, 66, 80);
const SELECTED: egui::Color32 = egui::Color32::from_rgb(38, 96, 138);
/// After this long without an answer, say so instead of a silent spinner.
const SLOW_REFRESH: Duration = Duration::from_secs(6);

struct CopyRequest {
    value: String,
    description: String,
}
struct CopyNotice {
    description: String,
    at: Instant,
}
struct Pending {
    started: Instant,
    receiver: Receiver<Snapshot>,
}

/// A request to start or restart an application on another machine.
struct RemoteLaunch {
    machine: String,
    app: String,
    name: String,
    relaunch: bool,
}

/// Anything the user asked for during this frame, applied after rendering.
#[derive(Default)]
struct Actions {
    copy: Option<CopyRequest>,
    tab: Option<Tab>,
    open_details: Option<String>,
    forget: Option<String>,
    remove_manual: Option<String>,
    match_display: Option<display_match::MatchRequest>,
    /// Ask a machine to start (`false`) or restart (`true`) PowerPoint Video Monitor.
    remote_launch: Option<RemoteLaunch>,
    /// Open the "Change IP address" form for this machine.
    change_ip: Option<String>,
}

pub struct App {
    tab: Tab,
    demo: bool,
    snapshot: Snapshot,
    /// Latest live reading, kept while demo data is shown; feeds discovery.
    live: Option<Snapshot>,
    /// When the shown snapshot was collected; `None` before the first result.
    updated: Option<Instant>,
    pending: Option<Pending>,
    config: Config,
    /// Where explicit saves go; `None` when the location is unknown.
    config_path: Option<PathBuf>,
    config_error: Option<String>,
    save_error: Option<String>,
    /// Preferences copied from a previous copy at start-up, until dismissed.
    recovered: Option<crate::recover::Recovered>,
    copied: Option<CopyNotice>,
    /// Text being edited for the machine role; `None` when not editing.
    role_edit: Option<String>,
    window_title: String,
    discovery: Option<Discovery>,
    machines: machines::MachinesUi,
    /// Network tab: list adapters whose link is down. Session only.
    show_disconnected: bool,
    /// Show every detail (descriptions, masks, detail grids). Session only;
    /// off by default so the essentials stand out.
    full_info: bool,
    capture: Option<capture::Capture>,
    display_match: display_match::DisplayMatch,
    apps: apps::AppsUi,
    net: net_change::NetChangeUi,
    /// Sign-in startup entry as last read; `None` until the Computer tab
    /// is shown. Never read or changed with demo data.
    startup: Option<Result<platform::autostart::Status, String>>,
}

impl App {
    /// `config_path` is where explicit saves (role, sharing, manual machines) go.
    pub fn new(config: Result<Config, String>, config_path: Option<PathBuf>, demo: bool) -> Self {
        let (config, config_error) = match config {
            Ok(config) => (config, None),
            Err(error) => (Config::default(), Some(error)),
        };
        let mut app = Self {
            tab: config.start_tab,
            demo,
            snapshot: Snapshot::default(),
            live: None,
            updated: None,
            pending: None,
            config,
            config_path,
            config_error,
            save_error: None,
            recovered: None,
            copied: None,
            role_edit: None,
            window_title: String::new(),
            discovery: None,
            machines: machines::MachinesUi::default(),
            show_disconnected: false,
            full_info: false,
            capture: None,
            display_match: display_match::DisplayMatch::default(),
            apps: apps::AppsUi::default(),
            net: net_change::NetChangeUi::default(),
            startup: None,
        };
        // Before anything else: undo a network change that was never confirmed.
        app.restore_network_journal();
        app.refresh();
        app
    }

    /// Preferences were taken from a previous copy: keep them beside this
    /// one and say where they came from.
    pub fn recovered(&mut self, found: crate::recover::Recovered) {
        if self.demo {
            return;
        }
        self.save_config();
        self.recovered = Some(found);
    }

    /// Debug: save a screenshot of every demo scene into `dir`, then close.
    /// Ignored unless the app shows demo data.
    pub fn with_capture(mut self, dir: PathBuf) -> Self {
        if self.demo {
            self.capture = Some(capture::Capture::new(dir));
            self.apply_scene(0);
        }
        self
    }

    /// The machine role, empty when not set.
    pub fn role(&self) -> &str {
        &self.config.role
    }

    /// Persist the configuration after an explicit user action. A failure keeps
    /// the change for this session and is shown; it never blocks the window.
    fn save_config(&mut self) {
        self.save_error = if self.demo {
            // Demo sessions (screenshots, debugging) never touch real preferences.
            None
        } else if self.config_error.is_some() {
            // Never replace a file that could not be read; the user may want it back.
            Some("The preferences file could not be read, so it was left untouched".into())
        } else {
            match &self.config_path {
                Some(path) => self.config.save(path).err(),
                None => Some("The preferences location is unknown".into()),
            }
        };
    }

    fn set_role(&mut self, role: &str) {
        let role = clean_role(role);
        self.config.role = role.clone();
        self.config.remember_role(&role);
        if let Some(discovery) = &self.discovery {
            discovery.set_role(&role);
        }
        self.save_config();
    }

    /// Start or stop network sharing. Stopping happens off the UI thread.
    pub fn set_sharing(&mut self, on: bool) {
        self.config.sharing = on;
        self.save_config();
        if on {
            if let Some(live) = self.live.clone() {
                self.start_discovery(&live);
            }
        } else if let Some(discovery) = self.discovery.take() {
            let _ = std::thread::Builder::new()
                .name("stage-info-stop".into())
                .spawn(move || discovery.stop());
        }
    }

    fn start_discovery(&mut self, live: &Snapshot) {
        if self.discovery.is_some() || !self.config.sharing {
            return;
        }
        let name = live
            .computer
            .clone()
            .unwrap_or_else(|| "Unnamed computer".into());
        let identity = Identity {
            id: discovery::machine_id(&name, Some(live)),
            name,
            role: self.config.role.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            os: std::env::consts::OS.into(),
            port: 0,
            addresses: discovery::announced_addresses(live),
            ..Identity::default()
        };
        let started = Discovery::start(identity, &self.config.manual_peers, Ports::default());
        started.set_capabilities(self.capabilities());
        started.set_snapshot(&self.shared_snapshot(live));
        self.discovery = Some(started);
    }

    /// Every live reading updates what this machine discloses.
    fn on_live(&mut self, live: Snapshot) {
        if let Some(discovery) = &self.discovery {
            discovery.set_snapshot(&self.shared_snapshot(&live));
        } else {
            self.start_discovery(&live);
        }
        self.live = Some(live);
    }

    /// Put back any unconfirmed output signal, stop sharing and say goodbye;
    /// used when the window closes.
    pub fn shutdown(&mut self) {
        self.restore_unconfirmed();
        self.undo_network_change();
        if let Some(discovery) = self.discovery.take() {
            discovery.stop();
        }
    }

    /// True while a live collection is running.
    pub fn is_refreshing(&self) -> bool {
        self.pending.is_some()
    }

    /// Demo data is immediate; live data is read on a worker thread. A newer
    /// request replaces an older one, whose late answer is then discarded.
    /// "Refresh now": read again and drop an old Match signal message,
    /// which would otherwise outlive the situation it describes.
    fn refresh_now(&mut self) {
        self.dismiss_match_notice();
        self.refresh();
    }

    fn refresh(&mut self) {
        if self.demo {
            self.pending = None;
            self.snapshot = model::demo();
            self.updated = Some(Instant::now());
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let specs = self.app_specs();
        let spawned = std::thread::Builder::new()
            .name("stage-info-collect".into())
            .spawn(move || {
                let _ = sender.send(platform::collect_with(&specs));
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(Pending {
                    started: Instant::now(),
                    receiver,
                });
            }
            Err(error) => self.fail(format!("Could not start reading: {error}")),
        }
    }

    fn fail(&mut self, error: String) {
        self.pending = None;
        self.snapshot = Snapshot {
            computer: self.snapshot.computer.take(),
            networks: Err(error.clone()),
            displays: Err(error.clone()),
            applications: Err(error),
            notes: Vec::new(),
            launchable: Vec::new(),
            system: None,
        };
        self.updated = Some(Instant::now());
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else {
            return;
        };
        match pending.receiver.try_recv() {
            Ok(snapshot) => {
                self.pending = None;
                // Never let a late live answer replace the visibly labelled demo.
                if !self.demo {
                    self.snapshot = snapshot.clone();
                    self.updated = Some(Instant::now());
                }
                self.on_live(snapshot);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.fail(
                    "The information reader stopped unexpectedly. Refresh to try again.".into(),
                );
            }
        }
    }

    fn copy_summary(&mut self) -> CopyRequest {
        CopyRequest {
            value: report::text(&self.snapshot, &self.config.role, self.demo),
            description: "Summary".into(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        configure_theme(ctx);
        self.poll();
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self.updated.is_some() {
            // Keep the "updated N s ago" label honest.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let title = if self.config.role.is_empty() {
            "Stage Info".to_string()
        } else {
            format!("{} — Stage Info", self.config.role)
        };
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        let mut actions = Actions::default();
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::F5)
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)
            {
                self.refresh_now();
            }
            if i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::C,
            ) {
                actions.copy = Some(self.copy_summary());
            }
        });

        set_full_info(ctx, self.full_info);
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(18, 10))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| self.header(ui, &mut actions));
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(18, 6)),
            )
            .show(ctx, |ui| {
                let machines = self.machines_online();
                navigation(
                    ui,
                    &mut self.tab,
                    self.snapshot.networks.as_ref().ok().map(Vec::len),
                    self.snapshot.displays.as_ref().ok().map(Vec::len),
                    machines,
                );
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(18, 12)),
            )
            .show(ctx, |ui| {
                self.notices(ui);
                let scroll_id = match self.tab {
                    Tab::Overview => "overview_scroll",
                    Tab::Network => "network_scroll",
                    Tab::Displays => "displays_scroll",
                    Tab::Machines => "machines_scroll",
                    Tab::Computer => "computer_scroll",
                };
                let offer = self.match_offer();
                let first_read = self.updated.is_none() && self.tab != Tab::Machines;
                egui::ScrollArea::vertical()
                    .id_salt(scroll_id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if first_read {
                            reading_card(ui);
                            return;
                        }
                        match self.tab {
                            Tab::Overview => {
                                overview(ui, &self.snapshot, self.full_info, offer, &mut actions);
                                self.applications_section(ui);
                                self.machines_strip(ui, &mut actions);
                            }
                            Tab::Machines => self.machines_tab(ui, &mut actions),
                            Tab::Computer => self.computer_tab(ui),
                            Tab::Network => {
                                network_details(
                                    ui,
                                    &self.snapshot,
                                    self.full_info,
                                    &mut self.show_disconnected,
                                    &mut actions,
                                );
                                self.network_change_setting(ui);
                            }
                            Tab::Displays => display_details(
                                ui,
                                &self.snapshot,
                                self.full_info,
                                offer,
                                &mut actions,
                            ),
                        }
                    });
            });

        self.details_window(ctx, &mut actions);
        if let Some(request) = actions.match_display.take() {
            self.start_match(request);
        }
        self.poll_match(ctx);
        self.match_dialog(ctx);
        if let Some(request) = actions.remote_launch.take() {
            self.request_remote_launch(request);
        }
        self.applications_frame(ctx);
        self.manage_window(ctx);
        if let Some(id) = actions.change_ip.take() {
            self.open_change_form(&id);
        }
        self.network_change_frame(ctx);
        if let Some(tab) = actions.tab {
            self.tab = tab;
        }
        self.apply_machine_actions(&mut actions);
        if let Some(CopyRequest { value, description }) = actions.copy {
            ctx.copy_text(value);
            self.copied = Some(CopyNotice {
                description,
                at: Instant::now(),
            });
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        // The role comes first; the actions sit beside it when there is room.
        if ui.available_width() < 700.0 || self.role_edit.is_some() {
            self.role_block(ui);
            ui.add_space(4.0);
            self.header_title(ui);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| self.header_actions(ui, actions));
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    self.role_block(ui);
                    ui.add_space(2.0);
                    self.header_title(ui);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    self.header_actions(ui, actions);
                });
            });
        }
    }

    fn header_title(&self, ui: &mut egui::Ui) {
        let title = self
            .snapshot
            .computer
            .as_deref()
            .unwrap_or("This computer, at a glance");
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("COMPUTER")
                    .size(10.0)
                    .strong()
                    .color(MUTED),
            );
            ui.add(
                egui::Label::new(egui::RichText::new(title).size(14.0).strong()).selectable(true),
            )
            .on_hover_text("Computer name");
            ui.label(
                egui::RichText::new(format!("· {}", self.status_line()))
                    .size(12.0)
                    .color(MUTED),
            );
        });
    }

    /// The machine role is the first thing people read: large, accented, and
    /// impossible to miss when it is not set yet.
    fn role_block(&mut self, ui: &mut egui::Ui) {
        let mut save = None;
        let mut cancel = false;
        let mut forget = None;
        let recent = self.config.recent_roles.clone();
        if let Some(edit) = &mut self.role_edit {
            egui::Frame::new()
                .fill(SELECTED.gamma_multiply(0.6))
                .stroke(egui::Stroke::new(2.0_f32, ACCENT))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("MACHINE ROLE").size(11.0).strong().color(ACCENT));
                    ui.label(
                        egui::RichText::new(
                            "What this computer does in the show. Other Stage Info machines see it.",
                        )
                        .size(12.0)
                        .color(MUTED),
                    );
                    ui.horizontal_wrapped(|ui| {
                        let field = ui.add(
                            egui::TextEdit::singleline(edit)
                                .hint_text("e.g. PowerPoint Main, PC Video 1, Timer")
                                .char_limit(ROLE_MAX_CHARS)
                                .font(egui::FontId::proportional(22.0))
                                .desired_width(320.0),
                        );
                        if !field.has_focus() && !field.lost_focus() {
                            field.request_focus();
                        }
                        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui
                            .add(egui::Button::new(egui::RichText::new("Save role").strong()).fill(ACCENT))
                            .clicked()
                            || enter
                        {
                            save = Some(edit.clone());
                        }
                        if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        }
                    });
                    if let Some(role) = role_suggestions(ui, &recent, &mut forget) {
                        *edit = role;
                    }
                });
        } else if self.config.role.is_empty() {
            let clicked = egui::Frame::new()
                .fill(WARNING.gamma_multiply(0.10))
                .stroke(egui::Stroke::new(2.0_f32, WARNING))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("MACHINE ROLE NOT SET")
                            .size(11.0)
                            .strong()
                            .color(WARNING),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Name what this computer does, e.g. PowerPoint Main, PC Video 1 or Timer, so the crew can tell machines apart.",
                        )
                        .size(13.0),
                    );
                    ui.add(egui::Button::new(egui::RichText::new("Set machine role").strong()).fill(SELECTED))
                        .clicked()
                })
                .inner;
            if clicked {
                self.role_edit = Some(String::new());
            }
        } else {
            let role = self.config.role.clone();
            let clicked = egui::Frame::new()
                .fill(SELECTED.gamma_multiply(0.55))
                .stroke(egui::Stroke::new(2.0_f32, ACCENT))
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("MACHINE ROLE")
                                    .size(11.0)
                                    .strong()
                                    .color(ACCENT),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&role)
                                        .size(24.0)
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .selectable(true),
                            )
                            .on_hover_text("What this computer does in the show");
                        });
                        ui.button("Edit role").clicked()
                    })
                    .inner
                })
                .inner;
            if clicked {
                self.role_edit = Some(role);
            }
        }
        if let Some(role) = forget {
            self.config.forget_role(&role);
            self.save_config();
        }
        if let Some(role) = save {
            self.role_edit = None;
            self.set_role(&role);
        } else if cancel {
            self.role_edit = None;
        }
    }

    fn status_line(&self) -> String {
        if let Some(pending) = &self.pending {
            let waited = pending.started.elapsed();
            if waited >= SLOW_REFRESH {
                return format!("Still reading… {} s", waited.as_secs());
            }
            return "Reading network and display information…".into();
        }
        match self.updated {
            Some(_) if self.demo => "Demo data · not this computer".into(),
            Some(at) => format!("Updated {}", ago(at.elapsed())),
            None => "Network addresses and display signals for show setup".into(),
        }
    }

    fn header_actions(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        let refreshing = self.pending.is_some();
        let label = if refreshing {
            "Reading…"
        } else {
            "Refresh now"
        };
        if ui
            .add_sized(
                [104.0, 30.0],
                egui::Button::new(egui::RichText::new(label).strong())
                    .fill(ACCENT)
                    .stroke(egui::Stroke::NONE),
            )
            .on_hover_text("Read everything again (F5 or Ctrl+R)")
            .clicked()
        {
            self.refresh_now();
        }
        let label = if self.full_info {
            "Less info"
        } else {
            "Full info"
        };
        if ui
            .add_sized(
                [84.0, 30.0],
                egui::Button::new(label).selected(self.full_info),
            )
            .on_hover_text(if self.full_info {
                "Show only the essentials"
            } else {
                "Show every detail: masks, gateways, DNS, scaling, explanations"
            })
            .clicked()
        {
            self.full_info = !self.full_info;
        }
        if ui
            .add_sized([112.0, 30.0], egui::Button::new("Copy summary"))
            .on_hover_text("Copy all information as plain text (Ctrl+Shift+C)")
            .clicked()
        {
            actions.copy = Some(self.copy_summary());
        }
    }

    fn notices(&mut self, ui: &mut egui::Ui) {
        self.match_notice(ui);
        self.network_notices(ui);
        if self.demo {
            banner(
                ui,
                WARNING,
                "DEMO DATA",
                "These are examples. They do not describe this computer.",
            );
        }
        if let Some(found) = &self.recovered {
            let mut text = format!(
                "The role and settings were copied from the previous copy at {}.",
                found.from.display()
            );
            if found.remote_reset {
                text.push_str(" Requests from other machines (start applications, change the network, accept without asking) are off until you turn them on again here.");
            }
            banner(ui, ACCENT, "PREFERENCES RECOVERED", &text);
            if ui.small_button("Dismiss").clicked() {
                self.recovered = None;
            }
            ui.add_space(6.0);
        }
        if let Some(e) = &self.save_error {
            banner(
                ui,
                WARNING,
                "PREFERENCES NOT SAVED",
                &format!("{e}. The change applies until Stage Info closes."),
            );
        }
        if let Some(e) = &self.config_error {
            banner(
                ui,
                WARNING,
                "PREFERENCES NOT LOADED",
                &format!("{e}. Defaults are in use; the file was not changed."),
            );
        }
        if let (Some(pending), Some(_)) = (&self.pending, self.updated) {
            let waited = pending.started.elapsed();
            if waited >= SLOW_REFRESH {
                banner(
                    ui,
                    WARNING,
                    "STILL WAITING",
                    &format!(
                        "The system has not answered for {} s. The values below are from the previous reading; Refresh now starts a new attempt.",
                        waited.as_secs()
                    ),
                );
            } else {
                banner(
                    ui,
                    ACCENT,
                    "REFRESHING",
                    "Showing the previous reading until new values arrive.",
                );
            }
        }
        for note in &self.snapshot.notes {
            banner(ui, ACCENT, "PLATFORM NOTE", note);
        }
        if let Some(n) = &self.copied {
            if n.at.elapsed() < Duration::from_secs(3) {
                banner(
                    ui,
                    GOOD,
                    "COPIED",
                    &format!("{} is ready to paste.", n.description),
                );
                ui.ctx().request_repaint_after(Duration::from_secs(3));
            } else {
                self.copied = None;
            }
        }
    }
}

fn ago(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0..=4 => "just now".into(),
        s @ 5..=59 => format!("{s} s ago"),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

fn configure_theme(ctx: &egui::Context) {
    ctx.style_mut(|s| {
        s.visuals = egui::Visuals::dark();
        s.visuals.panel_fill = BACKGROUND;
        s.visuals.faint_bg_color = RAISED;
        s.visuals.widgets.inactive.bg_fill = RAISED;
        s.visuals.widgets.inactive.weak_bg_fill = RAISED;
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
        s.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 55, 68);
        s.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
        s.visuals.widgets.active.bg_fill = ACCENT;
        s.visuals.selection.bg_fill = SELECTED;
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.interaction.selectable_labels = true;
    });
}

fn navigation(
    ui: &mut egui::Ui,
    current: &mut Tab,
    networks: Option<usize>,
    displays: Option<usize>,
    machines: Option<usize>,
) {
    ui.horizontal_wrapped(|ui| {
        for (tab, label, count) in [
            (Tab::Overview, "Overview", None),
            (Tab::Network, "Network", networks),
            (Tab::Displays, "Displays", displays),
            (Tab::Machines, "Machines", machines),
            (Tab::Computer, "Computer", None),
        ] {
            let selected = *current == tab;
            let label = count.map_or_else(|| label.into(), |count| format!("{label}  {count}"));
            let button =
                egui::Button::new(egui::RichText::new(label).strong().color(if selected {
                    egui::Color32::WHITE
                } else {
                    MUTED
                }))
                .selected(selected)
                .fill(if selected {
                    SELECTED
                } else {
                    egui::Color32::TRANSPARENT
                })
                .stroke(if selected {
                    egui::Stroke::new(1.0_f32, ACCENT)
                } else {
                    egui::Stroke::NONE
                });
            if ui.add(button.min_size(egui::vec2(84.0, 28.0))).clicked() {
                *current = tab;
            }
        }
    });
}

fn banner(ui: &mut egui::Ui, color: egui::Color32, title: &str, message: &str) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.65)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(title).size(12.0).strong().color(color));
                ui.label(message);
            });
        });
    ui.add_space(6.0);
}

const FULL_INFO: &str = "full-info";

/// Publish the "Full info" choice for this frame's free drawing functions.
fn set_full_info(ctx: &egui::Context, full: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(FULL_INFO), full));
}

/// Whether "Full info" is on (off when nothing was published, e.g. in tests).
pub(super) fn full_info(ui: &egui::Ui) -> bool {
    ui.ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new(FULL_INFO)))
        .unwrap_or(false)
}

/// Tab heading; the explanation only shows with "Full info".
fn section_heading(ui: &mut egui::Ui, eyebrow: &str, title: &str, description: &str) {
    // The tab already names the section: the eyebrow is for screen readers.
    let _ = eyebrow;
    ui.label(egui::RichText::new(title).size(18.0).strong());
    if full_info(ui) && !description.is_empty() {
        ui.label(egui::RichText::new(description).color(MUTED));
    }
    ui.add_space(2.0);
}

fn collection_heading(ui: &mut egui::Ui, title: &str, count: Option<usize>) -> egui::Response {
    let response = ui
        .horizontal(|ui| {
            ui.label(egui::RichText::new(title).size(11.0).strong().color(MUTED));
            if let Some(count) = count {
                pill(ui, ACCENT, &count.to_string());
            }
        })
        .response;
    ui.add_space(2.0);
    response
}

// ------------------------------------------------------------------ overview

fn overview(
    ui: &mut egui::Ui,
    s: &Snapshot,
    full: bool,
    offer: Option<display_match::MatchOffer>,
    actions: &mut Actions,
) {
    match &s.networks {
        Err(error) => {
            collection_heading(ui, "NETWORK CONNECTIONS", None);
            unavailable_card(ui, "Network information unavailable", error);
        }
        Ok(networks) => {
            let (main, other): (Vec<&Network>, Vec<&Network>) =
                networks.iter().partition(|n| n.is_prominent());
            collection_heading(ui, "NETWORK CONNECTIONS", Some(main.len()));
            if main.is_empty() {
                empty_card(
                    ui,
                    "No connected network adapters",
                    "Connect a network cable or Wi-Fi, then refresh.",
                );
            }
            for network in main {
                network_card(ui, network, full, actions);
            }
            if !other.is_empty() {
                let text = format!(
                    "{} more adapter{} (virtual, VPN or disconnected) in the Network tab",
                    other.len(),
                    if other.len() == 1 { "" } else { "s" }
                );
                if ui
                    .add(egui::Button::new(egui::RichText::new(text).color(MUTED)).frame(false))
                    .clicked()
                {
                    actions.tab = Some(Tab::Network);
                }
            }
        }
    }
    ui.add_space(10.0);
    match &s.displays {
        Err(error) => {
            collection_heading(ui, "CONNECTED DISPLAYS", None);
            unavailable_card(ui, "Display information unavailable", error);
        }
        Ok(displays) => {
            collection_heading(ui, "CONNECTED DISPLAYS", Some(displays.len()));
            display_cards(ui, displays, full, offer, actions);
        }
    }
}

// ------------------------------------------------------------------- network

fn network_details(
    ui: &mut egui::Ui,
    s: &Snapshot,
    full: bool,
    show_disconnected: &mut bool,
    actions: &mut Actions,
) {
    let networks = match &s.networks {
        Ok(networks) => networks,
        Err(error) => {
            section_heading(ui, "NETWORK", "Network adapters", "");
            unavailable_card(ui, "Network information unavailable", error);
            return;
        }
    };
    section_heading(
        ui,
        "NETWORK",
        &format!("Addresses by adapter · {} found", networks.len()),
        "Each address stays attached to its adapter so show networks are easy to distinguish.",
    );
    if networks.is_empty() {
        empty_card(
            ui,
            "No network adapters found",
            "Connect a network cable or Wi-Fi, then refresh.",
        );
        return;
    }
    network_list(ui, networks, full, show_disconnected, actions);
}

const REVEAL_DISCONNECTED: &str = "reveal-disconnected";

/// Scroll to the disconnected adapters the next time they are drawn.
fn reveal_disconnected(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(REVEAL_DISCONNECTED), true));
}

/// Connected adapters, then virtual/VPN ones; adapters whose link is down
/// stay behind a toggle so they do not crowd the addresses in use.
fn network_list(
    ui: &mut egui::Ui,
    networks: &[Network],
    detailed: bool,
    show_disconnected: &mut bool,
    actions: &mut Actions,
) {
    let (main, other): (Vec<&Network>, Vec<&Network>) =
        networks.iter().partition(|n| n.is_prominent());
    let (disconnected, virtual_up): (Vec<&Network>, Vec<&Network>) =
        other.into_iter().partition(|n| n.state == LinkState::Down);
    if !main.is_empty() {
        collection_heading(ui, "CONNECTED ADAPTERS", Some(main.len()));
        for network in main {
            network_card(ui, network, detailed, actions);
        }
    }
    if !virtual_up.is_empty() {
        ui.add_space(8.0);
        collection_heading(ui, "VIRTUAL AND VPN", Some(virtual_up.len()));
        for network in virtual_up {
            network_card(ui, network, detailed, actions);
        }
    }
    if disconnected.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let count = disconnected.len();
    let label = if *show_disconnected {
        "Hide disconnected connections".to_string()
    } else {
        format!(
            "Show {count} disconnected connection{}",
            if count == 1 { "" } else { "s" }
        )
    };
    if ui
        .add(egui::Button::new(egui::RichText::new(label).strong()))
        .on_hover_text("Adapters whose cable is unplugged or that are switched off")
        .clicked()
    {
        *show_disconnected = !*show_disconnected;
        if *show_disconnected {
            reveal_disconnected(ui.ctx());
        }
    }
    if *show_disconnected {
        ui.add_space(6.0);
        let reveal = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::new(REVEAL_DISCONNECTED)));
        let heading = collection_heading(ui, "DISCONNECTED", Some(count));
        if reveal == Some(true) {
            heading.scroll_to_me(Some(egui::Align::TOP));
        }
        for network in disconnected {
            network_card(ui, network, detailed, actions);
        }
    }
}

fn network_card(ui: &mut egui::Ui, network: &Network, detailed: bool, actions: &mut Actions) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&network.name).size(15.0).strong());
            pill(ui, MUTED, &network.kind.label().to_uppercase());
            let state_color = match network.state {
                LinkState::Up => GOOD,
                LinkState::Down => WARNING,
                LinkState::Unknown => MUTED,
            };
            // "Connected" goes without saying unless every detail is asked for.
            if detailed || network.state != LinkState::Up {
                pill(ui, state_color, &network.state.label().to_uppercase());
            }
        });
        if detailed && let Some(description) = &network.description {
            ui.label(egui::RichText::new(description).size(12.0).color(MUTED));
        }
        ui.add_space(4.0);
        if network.only_self_assigned_ipv4() {
            ui.label(
                egui::RichText::new(if detailed {
                    "Self-assigned address only: no DHCP server answered. Check the cable, switch or a manual address."
                } else {
                    "Self-assigned only: no DHCP answer"
                })
                .color(WARNING),
            );
        }
        let ipv4: Vec<&Address> = network.ipv4().collect();
        if ipv4.is_empty() {
            ui.label(
                egui::RichText::new("No IPv4 address assigned")
                    .size(14.0)
                    .color(MUTED),
            );
        }
        for (i, address) in ipv4.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            address_row(ui, address, detailed, actions);
        }
        if detailed {
            let ipv6: Vec<&Address> = network.ipv6().collect();
            let mut rows: Vec<(&str, String)> = Vec::new();
            for address in &ipv6 {
                let origin = address
                    .origin_label()
                    .map(|o| format!("  ({o})"))
                    .unwrap_or_default();
                let conflict = if address.conflict {
                    "  · CONFLICT"
                } else {
                    ""
                };
                rows.push((
                    "IPv6",
                    format!("{} {}{origin}{conflict}", address.ip, address.mask_label()),
                ));
            }
            if !network.gateways.is_empty() {
                rows.push(("Gateway", join_ips(&network.gateways)));
            }
            if !network.dns.is_empty() {
                rows.push(("DNS", join_ips(&network.dns)));
            }
            if let Some(dhcp) = network.dhcp {
                rows.push((
                    "IPv4 setup",
                    if dhcp { "DHCP (automatic)" } else { "Manual" }.into(),
                ));
            }
            if let Some(speed) = network.speed_bps {
                rows.push(("Link speed", speed_label(speed)));
            }
            if let Some(mac) = &network.mac {
                rows.push(("MAC", mac.clone()));
            }
            detail_grid(ui, &format!("net-{}", network.name), &rows);
        }
    });
    ui.add_space(6.0);
}

fn join_ips(ips: &[std::net::IpAddr]) -> String {
    ips.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn address_row(ui: &mut egui::Ui, a: &Address, detailed: bool, actions: &mut Actions) {
    let ip = a.ip.to_string();
    let mask = a.mask_label();
    if ui.available_width() >= 520.0 {
        ui.horizontal(|ui| {
            ui.vertical(|ui| address_value(ui, a, &ip, &mask, detailed));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                address_actions(ui, &ip, actions);
            });
        });
    } else {
        address_value(ui, a, &ip, &mask, detailed);
        ui.horizontal(|ui| address_actions(ui, &ip, actions));
    }
}

fn address_value(ui: &mut egui::Ui, a: &Address, ip: &str, mask: &str, detailed: bool) {
    // The origin is worth a line only when it is a warning, or on request.
    let origin = a.origin_label().filter(|_| detailed);
    if detailed || origin.is_some() || a.conflict {
        ui.horizontal(|ui| {
            if detailed {
                ui.label(
                    egui::RichText::new("IP ADDRESS")
                        .size(10.0)
                        .strong()
                        .color(MUTED),
                );
            }
            if let Some(origin) = origin {
                ui.label(
                    egui::RichText::new(origin.to_uppercase())
                        .size(10.0)
                        .color(if a.is_link_local() { WARNING } else { MUTED }),
                );
            }
            if a.conflict {
                pill(ui, WARNING, "ADDRESS CONFLICT");
            }
        });
    }
    ui.horizontal(|ui| {
        ui.add(egui::Label::new(egui::RichText::new(ip).size(24.0).strong()).selectable(true));
        if !detailed {
            ui.label(
                egui::RichText::new(format!("/{}", a.prefix()))
                    .size(15.0)
                    .color(MUTED),
            );
        }
    });
    if detailed {
        ui.label(
            egui::RichText::new(format!("Netmask  {mask}"))
                .size(13.0)
                .color(MUTED),
        );
    }
}

fn address_actions(ui: &mut egui::Ui, ip: &str, actions: &mut Actions) {
    if primary_copy(ui, "Copy IP").clicked() {
        actions.copy = Some(CopyRequest {
            value: ip.into(),
            description: "IP address".into(),
        });
    }
}

// ------------------------------------------------------------------ displays

fn display_details(
    ui: &mut egui::Ui,
    s: &Snapshot,
    full: bool,
    offer: Option<display_match::MatchOffer>,
    actions: &mut Actions,
) {
    match &s.displays {
        Err(error) => {
            section_heading(ui, "DISPLAYS", "Desktop and output signal", "");
            unavailable_card(ui, "Display information unavailable", error);
        }
        Ok(displays) => {
            section_heading(
                ui,
                "DISPLAYS",
                &format!("Desktop and output signal · {} found", displays.len()),
                "These values stay separate so OS scaling, rotation and output conversion remain visible.",
            );
            display_cards(ui, displays, full, offer, actions);
        }
    }
}

fn display_cards(
    ui: &mut egui::Ui,
    displays: &[Display],
    detailed: bool,
    offer: Option<display_match::MatchOffer>,
    actions: &mut Actions,
) {
    if displays.is_empty() {
        empty_card(
            ui,
            "No active displays",
            "Connect or wake a display, then refresh.",
        );
        return;
    }
    for display in displays {
        display_card(ui, displays, display, detailed, offer, actions);
        ui.add_space(6.0);
    }
}

fn display_card(
    ui: &mut egui::Ui,
    all: &[Display],
    d: &Display,
    detailed: bool,
    // `None` for other machines' displays and systems that cannot change them.
    offer: Option<display_match::MatchOffer>,
    actions: &mut Actions,
) {
    let duplicates = duplicates_of(all, d);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&d.name).size(15.0).strong());
            if d.primary == Some(true) {
                pill(ui, ACCENT, "PRIMARY");
            }
            if let Some(connector) = &d.connector {
                pill(ui, MUTED, &connector.to_uppercase());
            }
            if d.differs() {
                pill(ui, WARNING, "SIGNAL DIFFERS");
            }
            if !duplicates.is_empty() {
                pill(ui, ACCENT, "DUPLICATED");
            }
            if let Some(rotation) = d.rotation.filter(|r| *r != Rotation::None) {
                pill(ui, ACCENT, &rotation.label().to_uppercase());
            }
        });
        ui.add_space(2.0);
        let timing = d.timing_label();
        if d.desktop.is_some() && d.desktop == d.signal {
            // Desktop and signal are the same size (and not rotated): one box.
            resolution(ui, "RESOLUTION", d.signal, timing.as_deref());
        } else if ui.available_width() >= 600.0 {
            ui.columns(2, |cols| {
                resolution(&mut cols[0], "DESKTOP", d.desktop, None);
                resolution(&mut cols[1], "ACTIVE SIGNAL", d.signal, timing.as_deref());
            });
        } else {
            resolution(ui, "DESKTOP", d.desktop, None);
            ui.add_space(8.0);
            resolution(ui, "ACTIVE SIGNAL", d.signal, timing.as_deref());
        }
        if d.differs() {
            ui.add_space(4.0);
            let how = d.gpu_scaling.as_deref();
            let text = if detailed {
                let how = how
                    .map(|s| format!(" The graphics driver scales it ({s})."))
                    .unwrap_or_default();
                format!(
                    "The desktop canvas and the signal leaving the computer use different pixel sizes.{how}"
                )
            } else {
                how.map_or_else(
                    || "Scaled by the graphics driver".to_string(),
                    |s| format!("Scaled by the graphics driver ({s})"),
                )
            };
            ui.label(egui::RichText::new(text).color(WARNING));
            if let Some(offer) = offer
                && let Some(request) =
                    display_match::match_button(ui, offer, d, !duplicates.is_empty())
            {
                actions.match_display = Some(request);
            }
        } else if detailed
            && let Some(offer) = offer
            && let Some(request) = display_match::match_button(ui, offer, d, !duplicates.is_empty())
        {
            // The reverse, for testing or screens that need it: Full info only.
            actions.match_display = Some(request);
        }
        if detailed && let Some(rotation) = d.rotation.filter(|r| *r != Rotation::None) {
            ui.label(
                egui::RichText::new(format!(
                    "{}: the desktop is turned relative to the output signal.",
                    rotation.label()
                ))
                .color(ACCENT),
            );
        }
        if detailed && !duplicates.is_empty() {
            ui.label(
                egui::RichText::new(format!(
                    "Shows the same desktop as {}.",
                    duplicates.join(", ")
                ))
                .color(ACCENT),
            );
        }
        if detailed {
            let mut rows: Vec<(&str, String)> = Vec::new();
            if let Some(kind) = d.kind {
                rows.push((
                    "Type",
                    match kind {
                        DisplayKind::External => "External output",
                        DisplayKind::Internal => "Built-in screen",
                        DisplayKind::Virtual => "Virtual, remote or wireless output",
                    }
                    .into(),
                ));
            }
            if let Some(source) = &d.source {
                rows.push(("Desktop source", source.clone()));
            }
            if let Some((x, y)) = d.position {
                rows.push(("Position", format!("{x}, {y}")));
            }
            if let Some(scale) = d.os_scale_percent {
                rows.push(("OS scaling", format!("{scale}%")));
            }
            if let Some(scaling) = &d.gpu_scaling {
                rows.push(("GPU scaling", scaling.clone()));
            }
            if let Some(hdr) = d.hdr {
                rows.push(("HDR", if hdr { "On" } else { "Off (supported)" }.into()));
            }
            if let Some(bits) = d.bits_per_channel {
                rows.push(("Color depth", format!("{bits} bits per channel")));
            }
            if let Some(preferred) = d.preferred {
                let rate = d
                    .preferred_refresh_rate
                    .map(|r| format!(" @ {}", r.label()))
                    .unwrap_or_default();
                rows.push(("Screen prefers (EDID)", format!("{preferred}{rate}")));
            }
            detail_grid(ui, &format!("display-{}", d.name), &rows);
            ui.label(
                egui::RichText::new(
                    "A scaler, switcher or receiver downstream may change the signal again.",
                )
                .size(12.0)
                .color(MUTED),
            );
        }
    });
}

fn resolution(ui: &mut egui::Ui, label: &str, pixels: Option<Pixels>, timing: Option<&str>) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(21, 26, 33))
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(label).size(10.0).strong().color(MUTED));
            if let Some(pixels) = pixels {
                ui.add(
                    egui::Label::new(egui::RichText::new(pixels.to_string()).size(22.0).strong())
                        .selectable(true),
                );
            } else {
                ui.label(egui::RichText::new("Unavailable").size(19.0).color(MUTED));
            }
            if let Some(timing) = timing {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(timing)
                            .size(13.0)
                            .strong()
                            .color(ACCENT),
                    )
                    .selectable(true),
                );
            }
        });
}

// -------------------------------------------------------------------- pieces

/// Rows describing the computer's own facts; unknown values say so.
fn system_rows(system: Option<&crate::model::SystemInfo>) -> Vec<(&'static str, String)> {
    let unknown = || "unavailable".to_string();
    let Some(system) = system else {
        return vec![("System", "not reported".into())];
    };
    vec![
        ("System", system.os_version.clone().unwrap_or_else(unknown)),
        (
            "Uptime",
            system
                .uptime_seconds
                .map_or_else(unknown, crate::model::uptime_label),
        ),
        ("Power", system.power_label().unwrap_or_else(unknown)),
        (
            "Sound output",
            system.audio_output.clone().unwrap_or_else(unknown),
        ),
    ]
}

impl App {
    /// The Computer tab: who this computer is and its state, for a handover.
    fn computer_tab(&mut self, ui: &mut egui::Ui) {
        section_heading(
            ui,
            "COMPUTER",
            "This computer",
            "What it runs and its state, for a handover. Other machines see the same in their details window.",
        );
        let unknown = || "unavailable".to_string();
        let mut rows = vec![
            (
                "Computer name",
                self.snapshot.computer.clone().unwrap_or_else(unknown),
            ),
            (
                "Machine role",
                if self.config.role.is_empty() {
                    "not set".into()
                } else {
                    self.config.role.clone()
                },
            ),
        ];
        rows.extend(system_rows(self.snapshot.system.as_ref()));
        rows.push(("Stage Info", env!("CARGO_PKG_VERSION").into()));
        card(ui, |ui| detail_grid(ui, "computer-facts", &rows));
        ui.add_space(10.0);
        self.startup_card(ui);
    }

    /// "Start Stage Info when I sign in": adds or removes the per-user
    /// startup entry (`platform::autostart`) on the user's click only.
    fn startup_card(&mut self, ui: &mut egui::Ui) {
        use platform::autostart::{self, Status};
        if !autostart::SUPPORTED {
            return;
        }
        if self.startup.is_none() && !self.demo {
            self.startup = Some(autostart::status());
        }
        card(ui, |ui| {
            let status = self.startup.clone();
            let mut on = matches!(status, Some(Ok(Status::On)));
            let toggle = ui
                .add_enabled(
                    !self.demo && matches!(status, Some(Ok(_))),
                    egui::Checkbox::new(
                        &mut on,
                        egui::RichText::new("Start Stage Info when I sign in").strong(),
                    ),
                )
                .on_hover_text(
                    "Adds Stage Info to this user's startup programs; untick to remove it",
                )
                .on_disabled_hover_text(if self.demo {
                    "Not with example data"
                } else {
                    "The startup entry could not be read"
                });
            if toggle.changed() {
                self.startup = Some(if on {
                    autostart::enable()
                } else {
                    autostart::disable()
                });
            }
            match &self.startup {
                Some(Ok(Status::On | Status::Off)) | None => {}
                Some(Ok(status @ (Status::Disabled | Status::Elsewhere(_)))) => {
                    ui.label(
                        egui::RichText::new(status.label())
                            .size(12.0)
                            .color(WARNING),
                    );
                    let fix = if matches!(status, Status::Disabled) {
                        "Turn it back on"
                    } else {
                        "Start this copy instead"
                    };
                    if ui.button(fix).clicked() {
                        self.startup = Some(autostart::enable());
                    }
                }
                Some(Err(error)) => {
                    ui.label(egui::RichText::new(error).size(12.0).color(WARNING));
                }
            }
        });
    }
}

fn detail_grid(ui: &mut egui::Ui, id: &str, rows: &[(&str, String)]) {
    if rows.is_empty() {
        return;
    }
    ui.add_space(4.0);
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (label, value) in rows {
                ui.label(egui::RichText::new(*label).size(12.0).color(MUTED));
                ui.add(egui::Label::new(egui::RichText::new(value).size(13.0)).wrap());
                ui.end_row();
            }
        });
}

fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn empty_card(ui: &mut egui::Ui, title: &str, hint: &str) {
    card(ui, |ui| {
        ui.label(egui::RichText::new(title).size(16.0).strong().color(MUTED));
        ui.label(egui::RichText::new(hint).color(MUTED));
    });
    ui.add_space(6.0);
}

fn unavailable_card(ui: &mut egui::Ui, title: &str, reason: &str) {
    card(ui, |ui| {
        ui.label(
            egui::RichText::new(title)
                .size(16.0)
                .strong()
                .color(WARNING),
        );
        ui.add(egui::Label::new(reason).selectable(true));
        ui.label(
            egui::RichText::new("Other sections are unaffected. Refresh to try again.")
                .size(12.0)
                .color(MUTED),
        );
    });
    ui.add_space(6.0);
}

fn reading_card(ui: &mut egui::Ui) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                egui::RichText::new("Reading network and display information…")
                    .size(16.0)
                    .strong(),
            );
        });
    });
}

fn pill(ui: &mut egui::Ui, color: egui::Color32, text: &str) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.6)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).strong().color(color));
        });
}

fn primary_copy(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized(
        [76.0, 28.0],
        egui::Button::new(egui::RichText::new(text).strong())
            .fill(SELECTED)
            .stroke(egui::Stroke::new(1.0_f32, ACCENT)),
    )
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.capture_frame(ctx);
        self.show(ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

/// Previous roles of this computer (each removable) and common presets, as
/// clickable chips. Returns the role clicked; a removal goes into `forget`.
fn role_suggestions(
    ui: &mut egui::Ui,
    recent: &[String],
    forget: &mut Option<String>,
) -> Option<String> {
    let mut picked = None;
    if !recent.is_empty() {
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Used on this computer")
                .size(11.0)
                .color(MUTED),
        );
        ui.horizontal_wrapped(|ui| {
            for role in recent {
                ui.group(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if ui
                        .small_button(role)
                        .on_hover_text("Use this role")
                        .clicked()
                    {
                        picked = Some(role.clone());
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text("Remove from this list (e.g. a typo)")
                        .clicked()
                    {
                        *forget = Some(role.clone());
                    }
                });
            }
        });
    }
    ui.add_space(6.0);
    ui.label(egui::RichText::new("Suggestions").size(11.0).color(MUTED));
    ui.horizontal_wrapped(|ui| {
        for preset in crate::config::PRESET_ROLES.iter().copied() {
            if recent.iter().any(|r| r.eq_ignore_ascii_case(preset)) {
                continue;
            }
            if ui.small_button(preset).clicked() {
                picked = Some(preset.to_string());
            }
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AdapterKind, RefreshRate, ScanFormat};
    use std::net::Ipv4Addr;

    fn app_with(snapshot: Snapshot) -> App {
        App {
            tab: Tab::Overview,
            demo: false,
            snapshot,
            live: None,
            updated: Some(Instant::now()),
            pending: None,
            config: Config {
                sharing: false,
                ..Config::default()
            },
            config_path: None,
            config_error: None,
            save_error: None,
            recovered: None,
            copied: None,
            role_edit: None,
            window_title: String::new(),
            discovery: None,
            machines: machines::MachinesUi::default(),
            show_disconnected: false,
            full_info: false,
            capture: None,
            display_match: display_match::DisplayMatch::default(),
            net: net_change::NetChangeUi::default(),
            startup: None,
            apps: apps::AppsUi::default(),
        }
    }

    fn input(size: [f32; 2], events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            events,
            ..Default::default()
        }
    }

    fn render_every_tab(app: &mut App) {
        for (size, full) in [
            ([420.0, 360.0], false),
            ([780.0, 640.0], false),
            ([420.0, 360.0], true),
            ([780.0, 640.0], true),
        ] {
            app.full_info = full;
            let ctx = egui::Context::default();
            for tab in [
                Tab::Overview,
                Tab::Network,
                Tab::Displays,
                Tab::Machines,
                Tab::Computer,
            ] {
                app.tab = tab;
                let first = ctx.run(input(size, vec![]), |ctx| app.show(ctx));
                assert!(!first.shapes.is_empty());
                let scrolled = ctx.run(
                    input(
                        size,
                        vec![
                            egui::Event::PointerMoved(egui::pos2(200.0, 300.0)),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, -800.0),
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    ),
                    |ctx| app.show(ctx),
                );
                assert!(!scrolled.shapes.is_empty());
            }
        }
    }

    /// The debug capture walks every scene, answering its screenshot requests
    /// the way the native window would, and writes one image per scene.
    #[test]
    fn demo_capture_saves_every_scene_then_closes() {
        let dir = std::env::temp_dir().join(format!("stage-info-capture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new(Ok(Config::default()), None, true).with_capture(dir.clone());
        let ctx = egui::Context::default();
        let mut events = vec![];
        let mut finished = false;
        for _ in 0..400 {
            let output = ctx.run(input([780.0, 640.0], std::mem::take(&mut events)), |ctx| {
                finished |= app.capture_frame(ctx);
                app.show(ctx);
            });
            let requested = output.viewport_output.values().any(|v| {
                v.commands
                    .iter()
                    .any(|c| matches!(c, egui::ViewportCommand::Screenshot(_)))
            });
            if requested {
                events.push(egui::Event::Screenshot {
                    viewport_id: egui::ViewportId::ROOT,
                    user_data: Default::default(),
                    image: std::sync::Arc::new(egui::ColorImage::new([4, 3], egui::Color32::BLACK)),
                });
            }
            if finished {
                break;
            }
        }
        assert!(finished, "capture never finished");
        for scene in capture::SCENES {
            assert!(dir.join(format!("{scene}.ppm")).exists(), "{scene}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        // Live data never captures.
        let live = App::new(
            Ok(Config {
                sharing: false,
                ..Config::default()
            }),
            None,
            false,
        )
        .with_capture(std::env::temp_dir());
        assert!(live.capture.is_none());
    }

    /// A refused desktop change ends with a visible notice and no stuck job.
    /// (Off Windows, and for an output that does not exist, it is always refused.)
    #[test]
    fn refused_display_match_reports_and_leaves_nothing_pending() {
        let mut app = app_with(model::demo());
        app.start_match(display_match::MatchRequest {
            display: "Missing output".into(),
            source: r"\\.\STAGEINFO-NO-SUCH-DISPLAY".into(),
            size: crate::model::Pixels(1920, 1080),
            scale: false,
        });
        assert!(app.display_match.busy());
        let ctx = egui::Context::default();
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while app.display_match.busy() {
            assert!(Instant::now() < deadline, "display change never finished");
            let _ = ctx.run(input([780.0, 640.0], vec![]), |ctx| app.show(ctx));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let output = ctx.run(input([780.0, 640.0], vec![]), |ctx| app.show(ctx));
        assert!(!output.shapes.is_empty());
        assert!(
            texts(&output.shapes)
                .iter()
                .any(|t| t == "DISPLAY NOT CHANGED")
        );
        // Refresh now (F5) drops the old message.
        let f5 = egui::Event::Key {
            key: egui::Key::F5,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = ctx.run(input([780.0, 640.0], vec![f5]), |ctx| app.show(ctx));
        let output = ctx.run(input([780.0, 640.0], vec![]), |ctx| app.show(ctx));
        assert!(
            !texts(&output.shapes)
                .iter()
                .any(|t| t == "DISPLAY NOT CHANGED")
        );
        app.restore_unconfirmed();
        // The reverse ("Let the driver scale") ends the same way.
        app.start_match(display_match::MatchRequest {
            display: "Missing output".into(),
            source: r"\\.\STAGEINFO-NO-SUCH-DISPLAY".into(),
            size: crate::model::Pixels(1920, 1080),
            scale: true,
        });
        while app.display_match.busy() {
            assert!(Instant::now() < deadline, "display change never finished");
            let _ = ctx.run(input([780.0, 640.0], vec![]), |ctx| app.show(ctx));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // Demo sessions never start a change.
        let mut demo = App::new(Ok(Config::default()), None, true);
        demo.start_match(display_match::MatchRequest {
            display: "x".into(),
            source: "x".into(),
            size: crate::model::Pixels(1, 1),
            scale: false,
        });
        assert!(!demo.display_match.busy());
    }

    #[test]
    fn match_button_renders_in_every_state() {
        let displays = model::demo().displays.unwrap();
        let ctx = egui::Context::default();
        for (demo, busy, duplicated) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let _ = ctx.run(input([780.0, 640.0], vec![]), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let offer = display_match::MatchOffer { demo, busy };
                    let mut actions = Actions::default();
                    for display in &displays {
                        display_card(ui, &displays, display, true, Some(offer), &mut actions);
                        assert!(
                            display_match::match_button(ui, offer, display, duplicated).is_none()
                        );
                    }
                });
            });
        }
    }

    /// Every piece of text drawn in a frame.
    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    /// The essentials by default; "Full info" adds masks, explanations and
    /// detail rows. A display whose desktop and signal are the same size
    /// shows one resolution box without a "matching" pill.
    #[test]
    fn full_info_toggles_details_and_identical_sizes_show_one_box() {
        let mut app = app_with(model::demo());
        app.tab = Tab::Displays;
        let ctx = egui::Context::default();
        let frame = |app: &mut App| {
            let _ = ctx.run(input([780.0, 2400.0], vec![]), |ctx| app.show(ctx));
            texts(
                &ctx.run(input([780.0, 2400.0], vec![]), |ctx| app.show(ctx))
                    .shapes,
            )
        };
        let compact = frame(&mut app);
        assert!(compact.iter().any(|t| t == "RESOLUTION"), "{compact:?}");
        assert!(compact.iter().any(|t| t == "Full info"));
        assert!(!compact.iter().any(|t| t == "MATCHING"));
        assert!(!compact.iter().any(|t| t == "GPU scaling"));
        app.full_info = true;
        let full = frame(&mut app);
        assert!(full.iter().any(|t| t == "GPU scaling"), "{full:?}");
        assert!(full.iter().any(|t| t == "Less info"));
        app.tab = Tab::Network;
        assert!(frame(&mut app).iter().any(|t| t.starts_with("Netmask")));
        app.full_info = false;
        assert!(!frame(&mut app).iter().any(|t| t.starts_with("Netmask")));
    }

    #[test]
    fn many_interfaces_addresses_and_displays_scroll_in_every_tab() {
        let networks = (0..24)
            .map(|index| {
                let mut network = Network::new(
                    format!("Adapter {index:02} — long descriptive connection name"),
                    if index % 4 == 0 {
                        AdapterKind::Virtual
                    } else {
                        AdapterKind::Ethernet
                    },
                    if index % 5 == 0 {
                        LinkState::Down
                    } else {
                        LinkState::Up
                    },
                );
                network.addresses = (1..=3)
                    .map(|host| Address::new(Ipv4Addr::new(10, index, 0, host), 24).unwrap())
                    .collect();
                network.gateways = vec![Ipv4Addr::new(10, index, 0, 254).into()];
                network.speed_bps = Some(1_000_000_000);
                network.dhcp = Some(index % 2 == 0);
                network
            })
            .collect();
        let displays = (0..16)
            .map(|index| Display {
                name: format!("Display {index:02} — long descriptive output name"),
                desktop: Some(Pixels(1920, 1080)),
                signal: Some(if index % 2 == 0 {
                    Pixels(1920, 1080)
                } else {
                    Pixels(3840, 2160)
                }),
                refresh_rate: Some(
                    RefreshRate::new(
                        if index % 2 == 0 { 60 } else { 60_000 },
                        if index % 2 == 0 { 1 } else { 1_001 },
                    )
                    .unwrap(),
                ),
                scan_format: Some(if index % 3 == 0 {
                    ScanFormat::InterlacedUpperFirst
                } else {
                    ScanFormat::Progressive
                }),
                rotation: Some(if index % 4 == 0 {
                    Rotation::Cw90
                } else {
                    Rotation::None
                }),
                source: Some(format!("DISPLAY{}", index / 2)),
                gpu_scaling: (index % 2 == 1).then(|| "Stretched".into()),
                ..Display::default()
            })
            .collect();
        let mut app = app_with(Snapshot {
            computer: Some("TEST-PC".into()),
            networks: Ok(networks),
            displays: Ok(displays),
            applications: Ok(model::demo().applications.unwrap()),
            notes: vec!["A platform note".into()],
            launchable: Vec::new(),
            system: None,
        });
        render_every_tab(&mut app);
    }

    #[test]
    fn section_errors_render_without_hiding_the_other_section() {
        let mut app = app_with(Snapshot {
            computer: None,
            networks: Err("adapters unavailable".into()),
            displays: Ok(vec![]),
            applications: Err("not detected".into()),
            notes: vec![],
            launchable: Vec::new(),
            system: None,
        });
        render_every_tab(&mut app);
        app.snapshot.networks = Ok(vec![]);
        app.snapshot.displays = Err("displays unavailable".into());
        render_every_tab(&mut app);
    }

    #[test]
    fn late_live_result_never_replaces_demo_and_disconnect_is_reported() {
        let mut app = app_with(model::demo());
        app.demo = true;
        let (sender, receiver) = mpsc::channel();
        app.pending = Some(Pending {
            started: Instant::now(),
            receiver,
        });
        sender.send(Snapshot::default()).unwrap();
        app.poll();
        assert!(app.pending.is_none());
        assert_eq!(app.snapshot.computer.as_deref(), Some("EXAMPLE-PLAYBACK-1"));

        app.demo = false;
        let (sender, receiver) = mpsc::channel::<Snapshot>();
        app.pending = Some(Pending {
            started: Instant::now(),
            receiver,
        });
        app.poll();
        assert!(app.is_refreshing());
        drop(sender);
        app.poll();
        assert!(!app.is_refreshing());
        assert!(app.snapshot.networks.is_err() && app.snapshot.displays.is_err());
        assert_eq!(app.snapshot.computer.as_deref(), Some("EXAMPLE-PLAYBACK-1"));
    }

    #[test]
    fn refreshing_and_slow_states_render_with_previous_values() {
        let mut app = app_with(model::demo());
        let (_sender, receiver) = mpsc::channel::<Snapshot>();
        app.pending = Some(Pending {
            started: Instant::now(),
            receiver,
        });
        assert!(app.status_line().starts_with("Reading"));
        render_every_tab(&mut app);
        if let Some(pending) = &mut app.pending {
            pending.started = Instant::now() - SLOW_REFRESH;
        }
        assert!(app.status_line().starts_with("Still reading"));
        render_every_tab(&mut app);
        app.updated = None;
        render_every_tab(&mut app);
    }

    #[test]
    fn copy_summary_and_keyboard_shortcuts() {
        let mut app = app_with(model::demo());
        app.demo = true;
        let ctx = egui::Context::default();
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        };
        let output = ctx.run(
            egui::RawInput {
                modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                ..input([780.0, 640.0], vec![press(egui::Key::C)])
            },
            |ctx| app.show(ctx),
        );
        let copied =
            output.platform_output.commands.iter().any(
                |c| matches!(c, egui::OutputCommand::CopyText(t) if t.starts_with("DEMO DATA")),
            );
        assert!(copied, "summary copied with the demo heading");
        assert_eq!(
            app.copied.as_ref().map(|c| c.description.as_str()),
            Some("Summary")
        );
        let _ = ctx.run(
            input(
                [780.0, 640.0],
                vec![egui::Event::Key {
                    key: egui::Key::F5,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            ),
            |ctx| app.show(ctx),
        );
        assert!(!app.is_refreshing(), "demo refresh is immediate");
    }

    #[test]
    fn relative_update_times() {
        assert_eq!(ago(Duration::from_secs(2)), "just now");
        assert_eq!(ago(Duration::from_secs(42)), "42 s ago");
        assert_eq!(ago(Duration::from_secs(180)), "3 min ago");
        assert_eq!(ago(Duration::from_secs(7300)), "2 h ago");
    }
}
