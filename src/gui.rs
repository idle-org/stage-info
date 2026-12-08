//! Selectable values and explicit copy controls. Native queries run on a worker
//! thread; rendering only reads the latest snapshot.
use crate::{
    config::{Config, Tab},
    model::{
        self, Address, Display, DisplayKind, LinkState, Network, Pixels, Rotation, Snapshot,
        duplicates_of, speed_label,
    },
    platform, report,
};
use eframe::egui;
use std::{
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

/// Anything the user asked for during this frame, applied after rendering.
#[derive(Default)]
struct Actions {
    copy: Option<CopyRequest>,
    tab: Option<Tab>,
}

pub struct App {
    tab: Tab,
    demo: bool,
    snapshot: Snapshot,
    /// When the shown snapshot was collected; `None` before the first result.
    updated: Option<Instant>,
    pending: Option<Pending>,
    config_error: Option<String>,
    copied: Option<CopyNotice>,
}

impl App {
    pub fn new(config: Result<Config, String>, demo: bool) -> Self {
        let (tab, config_error) = match config {
            Ok(c) => (c.start_tab, None),
            Err(e) => (Tab::Overview, Some(e)),
        };
        let mut app = Self {
            tab,
            demo,
            snapshot: Snapshot::default(),
            updated: None,
            pending: None,
            config_error,
            copied: None,
        };
        app.refresh();
        app
    }

    /// True while a live collection is running.
    pub fn is_refreshing(&self) -> bool {
        self.pending.is_some()
    }

    /// Demo data is immediate; live data is read on a worker thread. A newer
    /// request replaces an older one, whose late answer is then discarded.
    fn refresh(&mut self) {
        if self.demo {
            self.pending = None;
            self.snapshot = model::demo();
            self.updated = Some(Instant::now());
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("stage-info-collect".into())
            .spawn(move || {
                let _ = sender.send(platform::collect());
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
            displays: Err(error),
            notes: Vec::new(),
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
                    self.snapshot = snapshot;
                    self.updated = Some(Instant::now());
                }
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
            value: report::text(&self.snapshot, self.demo),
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
        let mut actions = Actions::default();
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::F5)
                || i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)
            {
                self.refresh();
            }
            if i.consume_key(
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                egui::Key::C,
            ) {
                actions.copy = Some(self.copy_summary());
            }
        });

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(24, 16))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| self.header(ui, &mut actions));
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(24, 10)),
            )
            .show(ctx, |ui| {
                navigation(
                    ui,
                    &mut self.tab,
                    self.snapshot.networks.as_ref().ok().map(Vec::len),
                    self.snapshot.displays.as_ref().ok().map(Vec::len),
                );
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BACKGROUND)
                    .inner_margin(egui::Margin::symmetric(24, 16)),
            )
            .show(ctx, |ui| {
                self.notices(ui);
                let scroll_id = match self.tab {
                    Tab::Overview => "overview_scroll",
                    Tab::Network => "network_scroll",
                    Tab::Displays => "displays_scroll",
                };
                let first_read = self.updated.is_none();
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
                            Tab::Overview => overview(ui, &self.snapshot, &mut actions),
                            Tab::Network => network_details(ui, &self.snapshot, &mut actions),
                            Tab::Displays => display_details(ui, &self.snapshot, &mut actions),
                        }
                    });
            });

        if let Some(tab) = actions.tab {
            self.tab = tab;
        }
        if let Some(CopyRequest { value, description }) = actions.copy {
            ctx.copy_text(value);
            self.copied = Some(CopyNotice {
                description,
                at: Instant::now(),
            });
        }
    }

    fn header(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        if ui.available_width() < 700.0 {
            self.header_title(ui);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| self.header_actions(ui, actions));
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| self.header_title(ui));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.header_actions(ui, actions);
                });
            });
        }
    }

    fn header_title(&self, ui: &mut egui::Ui) {
        ui.label(
            egui::RichText::new("STAGE INFO")
                .size(12.0)
                .strong()
                .color(ACCENT),
        );
        let title = self
            .snapshot
            .computer
            .as_deref()
            .unwrap_or("This computer, at a glance");
        ui.add(egui::Label::new(egui::RichText::new(title).size(25.0).strong()).selectable(true))
            .on_hover_text("Computer name");
        ui.label(
            egui::RichText::new(self.status_line())
                .size(13.0)
                .color(MUTED),
        );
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
                [118.0, 38.0],
                egui::Button::new(egui::RichText::new(label).strong())
                    .fill(ACCENT)
                    .stroke(egui::Stroke::NONE),
            )
            .on_hover_text("Read everything again (F5 or Ctrl+R)")
            .clicked()
        {
            self.refresh();
        }
        if ui
            .add_sized([128.0, 38.0], egui::Button::new("Copy summary"))
            .on_hover_text("Copy all information as plain text (Ctrl+Shift+C)")
            .clicked()
        {
            actions.copy = Some(self.copy_summary());
        }
        if ui
            .add(egui::Checkbox::new(&mut self.demo, "Demo data"))
            .on_hover_text("Preview clearly marked example values")
            .changed()
        {
            self.refresh();
        }
    }

    fn notices(&mut self, ui: &mut egui::Ui) {
        if self.demo {
            banner(
                ui,
                WARNING,
                "DEMO DATA",
                "These are examples. They do not describe this computer.",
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
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
        s.interaction.selectable_labels = true;
    });
}

fn navigation(
    ui: &mut egui::Ui,
    current: &mut Tab,
    networks: Option<usize>,
    displays: Option<usize>,
) {
    ui.horizontal(|ui| {
        for (tab, label, count) in [
            (Tab::Overview, "Overview", None),
            (Tab::Network, "Network", networks),
            (Tab::Displays, "Displays", displays),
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
            if ui.add_sized([112.0, 34.0], button).clicked() {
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

fn section_heading(ui: &mut egui::Ui, eyebrow: &str, title: &str, description: &str) {
    ui.label(
        egui::RichText::new(eyebrow)
            .size(11.0)
            .strong()
            .color(ACCENT),
    );
    ui.label(egui::RichText::new(title).size(21.0).strong());
    ui.label(egui::RichText::new(description).color(MUTED));
    ui.add_space(6.0);
}

fn collection_heading(ui: &mut egui::Ui, title: &str, count: Option<usize>) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(11.0).strong().color(MUTED));
        if let Some(count) = count {
            pill(ui, ACCENT, &count.to_string());
        }
    });
    ui.add_space(2.0);
}

// ------------------------------------------------------------------ overview

fn overview(ui: &mut egui::Ui, s: &Snapshot, actions: &mut Actions) {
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
                network_card(ui, network, false, actions);
            }
            if !other.is_empty() {
                let text = format!(
                    "{} more adapter{} (virtual, VPN or disconnected) — open the Network tab",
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
    ui.add_space(18.0);
    match &s.displays {
        Err(error) => {
            collection_heading(ui, "CONNECTED DISPLAYS", None);
            unavailable_card(ui, "Display information unavailable", error);
        }
        Ok(displays) => {
            collection_heading(ui, "CONNECTED DISPLAYS", Some(displays.len()));
            display_cards(ui, displays, false, actions);
        }
    }
}

// ------------------------------------------------------------------- network

fn network_details(ui: &mut egui::Ui, s: &Snapshot, actions: &mut Actions) {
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
    let (main, other): (Vec<&Network>, Vec<&Network>) =
        networks.iter().partition(|n| n.is_prominent());
    if !main.is_empty() {
        collection_heading(ui, "CONNECTED ADAPTERS", Some(main.len()));
        for network in main {
            network_card(ui, network, true, actions);
        }
    }
    if !other.is_empty() {
        ui.add_space(8.0);
        collection_heading(ui, "VIRTUAL, VPN AND DISCONNECTED", Some(other.len()));
        for network in other {
            network_card(ui, network, true, actions);
        }
    }
}

fn network_card(ui: &mut egui::Ui, network: &Network, detailed: bool, actions: &mut Actions) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&network.name).size(16.0).strong());
            pill(ui, MUTED, &network.kind.label().to_uppercase());
            let state_color = match network.state {
                LinkState::Up => GOOD,
                LinkState::Down => WARNING,
                LinkState::Unknown => MUTED,
            };
            pill(ui, state_color, &network.state.label().to_uppercase());
        });
        if detailed && let Some(description) = &network.description {
            ui.label(egui::RichText::new(description).size(12.0).color(MUTED));
        }
        ui.add_space(4.0);
        if network.only_self_assigned_ipv4() {
            ui.label(
                egui::RichText::new(
                    "Self-assigned address only: no DHCP server answered. Check the cable, switch or a manual address.",
                )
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
            address_row(ui, address, actions);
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
    ui.add_space(10.0);
}

fn join_ips(ips: &[std::net::IpAddr]) -> String {
    ips.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn address_row(ui: &mut egui::Ui, a: &Address, actions: &mut Actions) {
    let ip = a.ip.to_string();
    let mask = a.mask_label();
    if ui.available_width() >= 520.0 {
        ui.horizontal(|ui| {
            ui.vertical(|ui| address_value(ui, a, &ip, &mask));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                address_actions(ui, &ip, &mask, actions);
            });
        });
    } else {
        address_value(ui, a, &ip, &mask);
        ui.horizontal(|ui| address_actions(ui, &ip, &mask, actions));
    }
}

fn address_value(ui: &mut egui::Ui, a: &Address, ip: &str, mask: &str) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("IP ADDRESS")
                .size(10.0)
                .strong()
                .color(MUTED),
        );
        if let Some(origin) = a.origin_label() {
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
    ui.add(egui::Label::new(egui::RichText::new(ip).size(30.0).strong()).selectable(true));
    ui.label(
        egui::RichText::new(format!("Netmask  {mask}"))
            .size(13.0)
            .color(MUTED),
    );
}

fn address_actions(ui: &mut egui::Ui, ip: &str, mask: &str, actions: &mut Actions) {
    if primary_copy(ui, "Copy IP").clicked() {
        actions.copy = Some(CopyRequest {
            value: ip.into(),
            description: "IP address".into(),
        });
    }
    if ui
        .add_sized([92.0, 36.0], egui::Button::new("Copy mask"))
        .clicked()
    {
        actions.copy = Some(CopyRequest {
            value: mask.into(),
            description: "Netmask".into(),
        });
    }
}

// ------------------------------------------------------------------ displays

fn display_details(ui: &mut egui::Ui, s: &Snapshot, actions: &mut Actions) {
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
            display_cards(ui, displays, true, actions);
        }
    }
}

fn display_cards(ui: &mut egui::Ui, displays: &[Display], detailed: bool, actions: &mut Actions) {
    if displays.is_empty() {
        empty_card(
            ui,
            "No active displays",
            "Connect or wake a display, then refresh.",
        );
        return;
    }
    for display in displays {
        display_card(ui, displays, display, detailed, actions);
        ui.add_space(10.0);
    }
}

fn display_card(
    ui: &mut egui::Ui,
    all: &[Display],
    d: &Display,
    detailed: bool,
    actions: &mut Actions,
) {
    let duplicates = duplicates_of(all, d);
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&d.name).size(16.0).strong());
            if d.primary == Some(true) {
                pill(ui, ACCENT, "PRIMARY");
            }
            if let Some(connector) = &d.connector {
                pill(ui, MUTED, &connector.to_uppercase());
            }
            if d.differs() {
                pill(ui, WARNING, "SIGNAL DIFFERS");
            } else if d.matches() {
                pill(ui, GOOD, "MATCHING");
            }
            if !duplicates.is_empty() {
                pill(ui, ACCENT, "DUPLICATED");
            }
        });
        ui.add_space(6.0);
        let timing = d.timing_label();
        if ui.available_width() >= 600.0 {
            ui.columns(2, |cols| {
                resolution(&mut cols[0], "DESKTOP", d.desktop, None, actions);
                resolution(
                    &mut cols[1],
                    "ACTIVE SIGNAL",
                    d.signal,
                    timing.as_deref(),
                    actions,
                );
            });
        } else {
            resolution(ui, "DESKTOP", d.desktop, None, actions);
            ui.add_space(8.0);
            resolution(ui, "ACTIVE SIGNAL", d.signal, timing.as_deref(), actions);
        }
        if d.differs() {
            ui.add_space(4.0);
            let how = d
                .gpu_scaling
                .as_deref()
                .map(|s| format!(" The graphics driver scales it ({s})."))
                .unwrap_or_default();
            ui.label(
                egui::RichText::new(format!(
                    "The desktop canvas and the signal leaving the computer use different pixel sizes.{how}"
                ))
                .color(WARNING),
            );
        }
        if let Some(rotation) = d.rotation.filter(|r| *r != Rotation::None) {
            ui.label(
                egui::RichText::new(format!(
                    "{}: the desktop is turned relative to the output signal.",
                    rotation.label()
                ))
                .color(ACCENT),
            );
        }
        if !duplicates.is_empty() {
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
            detail_grid(ui, &format!("display-{}", d.name), &rows);
        }
        ui.label(
            egui::RichText::new(
                "A scaler, switcher or receiver downstream may change the signal again.",
            )
            .size(12.0)
            .color(MUTED),
        );
    });
}

fn resolution(
    ui: &mut egui::Ui,
    label: &str,
    pixels: Option<Pixels>,
    timing: Option<&str>,
    actions: &mut Actions,
) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(21, 26, 33))
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(label).size(10.0).strong().color(MUTED));
            if let Some(pixels) = pixels {
                ui.add(
                    egui::Label::new(egui::RichText::new(pixels.to_string()).size(27.0).strong())
                        .selectable(true),
                );
            } else {
                ui.label(egui::RichText::new("Unavailable").size(23.0).color(MUTED));
            }
            if let Some(timing) = timing {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(timing)
                            .size(14.0)
                            .strong()
                            .color(ACCENT),
                    )
                    .selectable(true),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(pixels.is_some(), egui::Button::new("Copy resolution"))
                    .clicked()
                    && let Some(pixels) = pixels
                {
                    actions.copy = Some(CopyRequest {
                        value: pixels.to_string(),
                        description: format!("{label} resolution"),
                    });
                }
                if let Some(timing) = timing
                    && ui.button("Copy timing").clicked()
                {
                    actions.copy = Some(CopyRequest {
                        value: timing.into(),
                        description: format!("{label} timing"),
                    });
                }
            });
        });
}

// -------------------------------------------------------------------- pieces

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
        .corner_radius(10)
        .inner_margin(egui::Margin::same(18))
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
    ui.add_space(10.0);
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
    ui.add_space(10.0);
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
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).strong().color(color));
        });
}

fn primary_copy(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized(
        [82.0, 36.0],
        egui::Button::new(egui::RichText::new(text).strong())
            .fill(SELECTED)
            .stroke(egui::Stroke::new(1.0_f32, ACCENT)),
    )
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.show(ctx);
    }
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
            updated: Some(Instant::now()),
            pending: None,
            config_error: None,
            copied: None,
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
        for size in [[420.0, 360.0], [780.0, 640.0]] {
            let ctx = egui::Context::default();
            for tab in [Tab::Overview, Tab::Network, Tab::Displays] {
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
            notes: vec!["A platform note".into()],
        });
        render_every_tab(&mut app);
    }

    #[test]
    fn section_errors_render_without_hiding_the_other_section() {
        let mut app = app_with(Snapshot {
            computer: None,
            networks: Err("adapters unavailable".into()),
            displays: Ok(vec![]),
            notes: vec![],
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
