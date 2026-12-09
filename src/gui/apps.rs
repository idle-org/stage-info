//! Show applications: the local list with launch/relaunch of the applications
//! the user allows, the window that manages which applications are monitored
//! and where they are, the consent dialog for requests from other machines,
//! and the progress of requests sent to them. Nothing here blocks the window: native
//! calls are short process-table reads, and network requests run on a worker.
use super::{ACCENT, App, GOOD, MUTED, WARNING, collection_heading, unavailable_card};
use crate::{
    config::{self, AppSetting},
    discovery::{
        self,
        requests::{self, Action, Outcome},
    },
    model::{AppCategory, AppHealth, RunningApp},
    platform::apps::{self, AppSpec, Backend, Job, Phase},
};
use eframe::egui;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The "add an application" form.
#[derive(Default)]
struct NewApp {
    name: String,
    process: String,
    path: String,
    category: AppCategory,
}

/// How long a requester follows a request before giving up.
const REMOTE_DEADLINE: Duration = Duration::from_secs(120);

/// Progress of a request sent to another machine: outcome and whether final.
pub(super) type Progress = Arc<Mutex<(Outcome, bool)>>;

pub(super) struct AppsUi {
    backend: Box<dyn Backend>,
    /// The running local launch/relaunch, and the remote request it serves.
    job: Option<(Job, Option<String>)>,
    /// Result of the last finished local job.
    last_message: Option<(String, bool)>,
    /// Application to restart, awaiting local confirmation.
    confirm_relaunch: Option<AppSpec>,
    /// A request to another machine awaiting local confirmation, and its title.
    remote_confirm: Option<(super::RemoteLaunch, String)>,
    /// The "Manage applications" window is open.
    pub(super) manage_open: bool,
    /// Location fields being edited, by application id.
    path_edits: HashMap<String, String>,
    /// Result of "Find", by application id.
    found: HashMap<String, Option<PathBuf>>,
    new_app: NewApp,
    manage_error: Option<String>,
    /// The last request from another machine accepted without asking here.
    auto_accepted: Option<String>,
    /// Requests sent to another machine: title and progress (outcome, finished).
    remote: Option<(String, Progress)>,
    /// Scroll the Overview to this section (screenshots).
    pub(super) reveal: bool,
}

impl Default for AppsUi {
    fn default() -> Self {
        Self {
            backend: apps::backend(),
            job: None,
            last_message: None,
            confirm_relaunch: None,
            remote_confirm: None,
            manage_open: false,
            path_edits: HashMap::new(),
            found: HashMap::new(),
            new_app: NewApp::default(),
            manage_error: None,
            auto_accepted: None,
            remote: None,
            reveal: false,
        }
    }
}

/// One line per running application: name, instances, health and title.
pub(super) fn app_rows(ui: &mut egui::Ui, list: &[RunningApp]) {
    for app in list {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(app.label()).size(16.0).strong());
            if app.instances > 1 {
                ui.label(egui::RichText::new(format!("{} running", app.instances)).color(MUTED));
            }
            ui.label(
                egui::RichText::new(app.category.label())
                    .size(12.0)
                    .color(MUTED),
            );
            if let Some(detail) = &app.health_detail {
                let color = match app.health {
                    Some(AppHealth::Answering) => GOOD,
                    Some(AppHealth::NotAnswering) => WARNING,
                    None => MUTED,
                };
                let text = if app.unhealthy() {
                    format!("running, {detail}")
                } else {
                    detail.clone()
                };
                ui.label(egui::RichText::new(text).color(color));
            }
            if let Some(title) = &app.title {
                ui.add(egui::Label::new(egui::RichText::new(title).color(ACCENT)).selectable(true))
                    .on_hover_text("What it has open");
            }
        });
    }
}

fn outcome_for(job: &Job) -> Outcome {
    match &job.phase {
        Phase::Closing { .. } => Outcome::Working(job.message()),
        Phase::AskTerminate => Outcome::Working(format!(
            "{} did not close; waiting for confirmation there to end it",
            job.entry.name
        )),
        Phase::Started(_) => Outcome::Done(format!(
            "{} started; its card shows ✔ once it answers",
            job.entry.name
        )),
        Phase::Failed(reason) => Outcome::Failed(reason.clone()),
        Phase::Cancelled => Outcome::Refused("cancelled at that computer".into()),
    }
}

impl App {
    /// Capabilities this machine offers others, from the opt-in setting.
    pub(super) fn capabilities(&self) -> Vec<String> {
        let mut capabilities = Vec::new();
        if apps::LAUNCH_SUPPORTED && self.config.allow_remote_launch && !self.demo {
            capabilities.push(requests::APP_LAUNCH.to_string());
        }
        if self.network_change_offered() {
            capabilities.push(crate::platform::net_change::CAPABILITY.to_string());
        }
        capabilities
    }

    /// Whether a request is accepted without asking here: only launches of an
    /// application allowed to start, while remote launch and its automatic
    /// acceptance (for all, or for that application) are on. Never with demo data.
    pub(super) fn auto_accepts(&self, action: &Action) -> bool {
        let Action::AppLaunch { app, .. } = action else {
            return false;
        };
        apps::LAUNCH_SUPPORTED
            && !self.demo
            && self.config.auto_accepts(app)
            && self
                .app_specs()
                .iter()
                .any(|s| s.id == *app && s.monitor && s.launchable)
    }

    /// Local list (Overview): running applications, launch buttons, settings.
    pub(super) fn applications_section(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        if self.apps.reveal {
            ui.scroll_to_cursor_animation(
                Some(egui::Align::TOP),
                egui::style::ScrollAnimation::none(),
            );
        }
        let count = self.snapshot.applications.as_ref().ok().map(Vec::len);
        collection_heading(ui, "SHOW APPLICATIONS", count);
        match &self.snapshot.applications {
            Err(error) => unavailable_card(ui, "Show applications unavailable", error),
            Ok(list) if list.is_empty() => {
                ui.label(egui::RichText::new("No known show application is running.").color(MUTED));
            }
            Ok(list) => app_rows(ui, list),
        }
        let specs = self.app_specs();
        let launchable: Vec<&AppSpec> =
            specs.iter().filter(|s| s.monitor && s.launchable).collect();
        if (apps::LAUNCH_SUPPORTED || self.demo) && !launchable.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let busy = self.apps.job.is_some();
                let enabled = !busy && !self.demo;
                for spec in &launchable {
                    let running = self.snapshot.applications().iter().any(|a| a.id == spec.id);
                    let label = if running {
                        format!("Restart {}…", spec.name)
                    } else {
                        format!("Start {}", spec.name)
                    };
                    let response = ui
                        .add_enabled(enabled, egui::Button::new(label))
                        .on_disabled_hover_text(if self.demo {
                            "Not available with example data"
                        } else {
                            "Already in progress"
                        });
                    if response.clicked() {
                        if running {
                            self.apps.confirm_relaunch = Some((*spec).clone());
                        } else {
                            self.apps.job =
                                Some((Job::launch(spec, self.apps.backend.as_ref()), None));
                        }
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                if let Some((job, _)) = &self.apps.job {
                    ui.label(egui::RichText::new(job.message()).color(MUTED));
                } else if let Some((message, failed)) = &self.apps.last_message {
                    ui.label(egui::RichText::new(message).color(if *failed {
                        WARNING
                    } else {
                        MUTED
                    }));
                }
            });
            if let Some(question) = &self.apps.auto_accepted {
                ui.label(
                    egui::RichText::new(format!("Accepted without asking: {question}"))
                        .size(12.0)
                        .color(MUTED),
                );
            }
        }
        ui.add_space(4.0);
        if ui
            .add_enabled(!self.demo, egui::Button::new("Manage applications…"))
            .on_hover_text("Choose which applications to watch, which may be started from here, and where they are")
            .on_disabled_hover_text("Not available with example data")
            .clicked()
        {
            self.open_manage();
        }
        let mut changed = false;
        if apps::LAUNCH_SUPPORTED || self.demo {
            changed |= ui
                .checkbox(
                    &mut self.config.allow_remote_launch,
                    "Let other machines ask to start or restart these applications here",
                )
                .on_hover_text(
                    "Off by default. Only applications allowed to start from here, and each \
                     request still needs someone here to accept it unless chosen below.",
                )
                .changed();
            ui.indent("auto-accept-remote-launch", |ui| {
                changed |= ui
                    .add_enabled(
                        self.config.allow_remote_launch,
                        egui::Checkbox::new(
                            &mut self.config.auto_accept_remote_launch,
                            "Accept their requests without asking (every application allowed to start)",
                        ),
                    )
                    .on_hover_text(
                        "Off by default. Anyone on this network can send a request and Stage Info \
                         cannot verify who sent it. Ending an application that does not close \
                         still asks here. To accept only some applications, tick them under \
                         Auto-accept in Manage applications.",
                    )
                    .changed();
            });
        }
        changed |= ui
            .checkbox(
                &mut self.config.share_app_titles,
                "Share open presentation names with other machines",
            )
            .changed();
        if changed {
            self.save_config();
            self.publish_apps();
        }
    }

    /// Every application this computer knows, with the user's settings.
    pub(super) fn app_specs(&self) -> Vec<AppSpec> {
        apps::specs(&self.config.applications)
    }

    /// Tell other machines about changed settings (capabilities, launchable list).
    fn publish_apps(&self) {
        if let Some(discovery) = &self.discovery {
            discovery.set_capabilities(self.capabilities());
            if let Some(live) = &self.live {
                discovery.set_snapshot(&self.shared_snapshot(live));
            }
        }
    }

    pub(super) fn open_manage(&mut self) {
        self.apps.manage_open = true;
        self.apps.manage_error = None;
        self.apps.found.clear();
        self.apps.path_edits = self
            .app_specs()
            .into_iter()
            .map(|spec| {
                let path = spec
                    .path
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                (spec.id, path)
            })
            .collect();
    }

    /// Save application settings, then read again so the list follows.
    fn applications_changed(&mut self) {
        self.config.tidy_applications();
        self.save_config();
        self.publish_apps();
        self.refresh();
    }

    /// Set or clear an application's location; `Err` when it is not valid.
    fn set_app_path(&mut self, id: &str, text: &str) -> Result<(), String> {
        let text = text.trim().trim_matches('"').trim();
        let path = (!text.is_empty()).then(|| text.to_string());
        let setting = self.config.app_setting(id);
        let previous = std::mem::replace(&mut setting.path, path);
        let catalog = apps::entry(id).is_some();
        if let Err(error) = setting.validate(catalog) {
            setting.path = previous;
            return Err(error);
        }
        Ok(())
    }

    fn add_app(&mut self) -> Result<(), String> {
        let form = &self.apps.new_app;
        let taken: Vec<String> = self.app_specs().into_iter().map(|s| s.id).collect();
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        let text = |t: &str| {
            let t = t.trim().trim_matches('"').trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        let setting = AppSetting {
            id: config::custom_app_id(&form.name, &taken),
            monitor: true,
            launch: Some(false),
            auto_accept: false,
            path: text(&form.path),
            name: text(&form.name),
            process: text(&form.process),
            category: Some(form.category),
        };
        setting.validate(false)?;
        if self.config.applications.len() >= config::APPS_MAX {
            return Err(format!("At most {} applications", config::APPS_MAX));
        }
        self.config.applications.push(setting);
        self.apps.new_app = NewApp::default();
        Ok(())
    }

    /// The "Manage applications" window.
    pub(super) fn manage_window(&mut self, ctx: &egui::Context) {
        if !self.apps.manage_open {
            return;
        }
        let mut open = true;
        let mut changed = false;
        let mut remove = None;
        let specs = self.app_specs();
        egui::Window::new(egui::RichText::new("Show applications").strong())
            .id(egui::Id::new("manage-applications"))
            .open(&mut open)
            .default_size([860.0, 560.0])
            .min_width(800.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Watched applications appear on this computer and on other machines when \
                         they run. Ticked under Start, they can be started and restarted from \
                         here (Windows), and asked for by other machines when allowed; ticked \
                         under Auto-accept, those requests are accepted without asking. Leave \
                         Location empty to search beside Stage Info, Config Central, the program \
                         folders, Downloads, Documents and Desktop.",
                    )
                    .size(12.0)
                    .color(MUTED),
                );
                ui.add_space(6.0);
                egui::Grid::new("applications-grid")
                    .num_columns(6)
                    .spacing([10.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for header in ["Watch", "Application", "Start", "Auto-accept", "Location", ""] {
                            ui.label(egui::RichText::new(header).size(12.0).strong().color(MUTED));
                        }
                        ui.end_row();
                        for spec in &specs {
                            let mut monitor = spec.monitor;
                            if ui.checkbox(&mut monitor, "").on_hover_text("Watch for it").changed() {
                                self.config.app_setting(&spec.id).monitor = monitor;
                                changed = true;
                            }
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&spec.name).strong())
                                        .extend(),
                                );
                                let process = spec.executable().unwrap_or_default();
                                let kind = if spec.custom { "added" } else { spec.category.label() };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("{kind} · {process}"))
                                            .size(11.0)
                                            .color(MUTED),
                                    )
                                    .extend(),
                                );
                            });
                            let mut launch = spec.launchable;
                            if ui
                                .add_enabled(spec.monitor, egui::Checkbox::new(&mut launch, ""))
                                .on_hover_text(if apps::LAUNCH_SUPPORTED {
                                    "Offer to start and restart it (closing it asks first)"
                                } else {
                                    "Starting applications is only available on Windows; the setting is kept"
                                })
                                .changed()
                            {
                                self.config.app_setting(&spec.id).launch = Some(launch);
                                changed = true;
                            }
                            let every = self.config.auto_accept_remote_launch;
                            let mut auto = spec.auto_accept || every;
                            if ui
                                .add_enabled(
                                    spec.monitor && spec.launchable && !every,
                                    egui::Checkbox::new(&mut auto, ""),
                                )
                                .on_hover_text(
                                    "Accept other machines' requests to start or restart it without \
                                     asking here (when other machines may ask; see Show applications)",
                                )
                                .on_disabled_hover_text(if every {
                                    "Every application allowed to start is accepted without asking \
                                     (setting under Show applications)"
                                } else {
                                    "Only for applications ticked under Start"
                                })
                                .changed()
                            {
                                self.config.app_setting(&spec.id).auto_accept = auto;
                                changed = true;
                            }
                            ui.vertical(|ui| {
                                let edit = self.apps.path_edits.entry(spec.id.clone()).or_default();
                                let field = ui.add_sized(
                                    [300.0, 22.0],
                                    egui::TextEdit::singleline(edit).hint_text("found automatically"),
                                );
                                if field.lost_focus() {
                                    let text = edit.clone();
                                    let current = spec.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                                    if text.trim() != current {
                                        match self.set_app_path(&spec.id, &text) {
                                            Ok(()) => {
                                                changed = true;
                                                self.apps.manage_error = None;
                                            }
                                            Err(error) => self.apps.manage_error = Some(error),
                                        }
                                    }
                                }
                                if let Some(path) = &spec.path
                                    && !path.is_file()
                                {
                                    ui.label(egui::RichText::new("No file there").size(11.0).color(WARNING));
                                }
                                if let Some(found) = self.apps.found.get(&spec.id) {
                                    let text = found.as_ref().map_or_else(
                                        || "Not found".to_string(),
                                        |p| format!("Found: {}", p.display()),
                                    );
                                    ui.label(egui::RichText::new(text).size(11.0).color(MUTED));
                                }
                            });
                            ui.horizontal(|ui| {
                                if apps::LAUNCH_SUPPORTED
                                    && ui.small_button("Find").on_hover_text("Look for it now").clicked()
                                {
                                    let mut search = spec.clone();
                                    search.path = None;
                                    let found = self.apps.backend.locate(&search);
                                    self.apps.found.insert(spec.id.clone(), found);
                                }
                                if let Some(Some(found)) = self.apps.found.get(&spec.id)
                                    && spec.path.as_ref() != Some(found)
                                    && ui.small_button("Use").on_hover_text("Save this location").clicked()
                                {
                                    let text = found.display().to_string();
                                    if self.set_app_path(&spec.id, &text).is_ok() {
                                        self.apps.path_edits.insert(spec.id.clone(), text);
                                        changed = true;
                                    }
                                }
                                if spec.custom && ui.small_button("Remove").clicked() {
                                    remove = Some(spec.id.clone());
                                }
                            });
                            ui.end_row();
                        }
                    });
                ui.add_space(10.0);
                collection_heading(ui, "ADD AN APPLICATION", None);
                let form = &mut self.apps.new_app;
                egui::Grid::new("add-application")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut form.name).hint_text("Millumin"));
                        ui.end_row();
                        ui.label("Executable");
                        ui.add(
                            egui::TextEdit::singleline(&mut form.process)
                                .hint_text("Millumin.exe (or leave empty and give the location)"),
                        );
                        ui.end_row();
                        ui.label("Location");
                        ui.add(
                            egui::TextEdit::singleline(&mut form.path)
                                .hint_text(r"C:\Program Files\Millumin\Millumin.exe (optional)")
                                .desired_width(360.0),
                        );
                        ui.end_row();
                        ui.label("Kind");
                        egui::ComboBox::from_id_salt("add-application-kind")
                            .selected_text(form.category.label())
                            .show_ui(ui, |ui| {
                                for category in [
                                    AppCategory::Presentation,
                                    AppCategory::Playback,
                                    AppCategory::ShowControl,
                                    AppCategory::Streaming,
                                    AppCategory::StageTools,
                                    AppCategory::Other,
                                ] {
                                    ui.selectable_value(&mut form.category, category, category.label());
                                }
                            });
                        ui.end_row();
                    });
                if ui.button("Add").clicked() {
                    match self.add_app() {
                        Ok(()) => {
                            self.apps.manage_error = None;
                            changed = true;
                        }
                        Err(error) => self.apps.manage_error = Some(error),
                    }
                }
                if let Some(error) = &self.apps.manage_error {
                    ui.label(egui::RichText::new(error).color(WARNING));
                }
                if let Some(error) = &self.save_error {
                    ui.label(egui::RichText::new(error).color(WARNING));
                }
            });
        if let Some(id) = remove {
            self.config.applications.retain(|a| a.id != id);
            changed = true;
        }
        if changed {
            self.applications_changed();
            let edits = std::mem::take(&mut self.apps.path_edits);
            self.open_manage();
            // Keep text still being typed in other rows.
            for (id, text) in edits {
                self.apps.path_edits.insert(id, text);
            }
        }
        if !open {
            self.apps.manage_open = false;
        }
    }

    /// The reading other machines receive: titles only when opted in.
    pub(super) fn shared_snapshot(&self, live: &crate::model::Snapshot) -> crate::model::Snapshot {
        let mut shared = if self.config.share_app_titles {
            live.clone()
        } else {
            live.clone().without_app_titles()
        };
        shared.launchable =
            if apps::LAUNCH_SUPPORTED && self.config.allow_remote_launch && !self.demo {
                apps::launchable(&self.app_specs())
            } else {
                Vec::new()
            };
        shared
    }

    /// Ask another machine to start or restart one of its applications.
    pub(super) fn request_remote_launch(&mut self, request: super::RemoteLaunch) {
        let title = self
            .rows()
            .into_iter()
            .find(|r| r.id == request.machine)
            .map_or_else(|| request.machine.clone(), |r| r.title().to_string());
        self.apps.remote_confirm = Some((request, title));
    }

    fn send_remote(&mut self, request: &super::RemoteLaunch, title: String) {
        let id = request.machine.as_str();
        let (app, relaunch) = (request.app.clone(), request.relaunch);
        let Some(discovery) = &self.discovery else {
            return;
        };
        let local = discovery.local();
        let targets = discovery
            .state()
            .peers
            .get(id)
            .map(discovery::Peer::targets)
            .unwrap_or_default();
        let progress = Arc::new(Mutex::new((Outcome::Working("Sending…".into()), false)));
        let worker = Arc::clone(&progress);
        let spawned = std::thread::Builder::new()
            .name("stage-info-request".into())
            .spawn(move || {
                let set = |outcome: Outcome| {
                    let finished = outcome.finished();
                    if let Ok(mut slot) = worker.lock() {
                        *slot = (outcome, finished);
                    }
                    finished
                };
                let request_id = requests::new_request_id();
                let line = requests::app_launch_line(&request_id, &app, relaunch, &local);
                let mut outcome = match discovery::ask(&targets, &line) {
                    Ok(reply) => Outcome::from_reply(&reply),
                    Err(error) => Outcome::Failed(error),
                };
                let deadline = Instant::now() + REMOTE_DEADLINE;
                while !set(outcome.clone()) {
                    if Instant::now() >= deadline {
                        set(Outcome::Unknown(
                            "no final answer within two minutes".into(),
                        ));
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                    if let Ok(reply) =
                        discovery::ask(&targets, &requests::status_query_line(&request_id))
                    {
                        outcome = Outcome::from_reply(&reply);
                    }
                }
            });
        if spawned.is_err() {
            progress
                .lock()
                .map(|mut p| *p = (Outcome::Failed("could not start".into()), true))
                .ok();
        }
        self.apps.remote = Some((title, progress));
    }

    fn finish_job(&mut self) {
        let Some((job, request)) = &mut self.apps.job else {
            return;
        };
        job.tick(self.apps.backend.as_ref(), Instant::now());
        if let (Some(request), Some(discovery)) = (request.as_ref(), &self.discovery) {
            discovery.state().inbox.set(request, outcome_for(job));
        }
        if job.finished() {
            let failed = matches!(job.phase, Phase::Failed(_));
            self.apps.last_message = Some((job.message(), failed));
            self.apps.job = None;
        }
    }

    /// Every frame: dialogs, the local job, remote progress, capabilities.
    pub(super) fn applications_frame(&mut self, ctx: &egui::Context) {
        let capabilities = self.capabilities();
        if let Some(discovery) = &self.discovery {
            discovery.set_capabilities(capabilities);
        }
        self.finish_job();
        let mut active = self.apps.job.is_some() || self.apps.remote.is_some();

        // Consent for a request from another machine.
        let pending = self.discovery.as_ref().and_then(|d| {
            let mut state = d.state();
            state.inbox.expire(Instant::now());
            state.inbox.pending.clone()
        });
        if let Some(incoming) = pending {
            active = true;
            let auto = self.auto_accepts(&incoming.action);
            let mut decision = auto.then_some(true);
            if !auto {
                egui::Window::new("Request from another machine")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(egui::RichText::new(incoming.question()).size(16.0));
                        ui.label(
                        egui::RichText::new(format!(
                            "Refused automatically in {} s. Stage Info cannot verify who sent it.",
                            incoming.seconds_left(Instant::now())
                        ))
                        .color(MUTED),
                    );
                        ui.horizontal(|ui| {
                            if ui.button("Accept").clicked() {
                                decision = Some(true);
                            }
                            if ui.button("Refuse").clicked() {
                                decision = Some(false);
                            }
                        });
                    });
            }
            let accepted = match (decision, &self.discovery) {
                (Some(accept), Some(discovery)) => discovery.state().inbox.decide(accept),
                _ => None,
            };
            if accepted
                .as_ref()
                .is_some_and(|i| matches!(i.action, Action::Ipv4Change { .. }))
            {
                if let Some(incoming) = accepted {
                    self.start_ipv4_change(incoming);
                }
            } else if let (Some(incoming), Some(discovery)) = (accepted, &self.discovery)
                && let Action::AppLaunch { app, relaunch, .. } = &incoming.action
            {
                // Settings may have changed since the request arrived: check again.
                let spec = self
                    .app_specs()
                    .into_iter()
                    .find(|s| s.id == *app && s.monitor && s.launchable);
                let backend = self.apps.backend.as_ref();
                let job = match spec {
                    _ if self.apps.job.is_some() => Err("busy with another launch"),
                    Some(spec) if *relaunch => Ok(Job::relaunch(&spec, backend, Instant::now())),
                    Some(spec) => Ok(Job::launch(&spec, backend)),
                    None => Err("that application may no longer be started there"),
                };
                if auto {
                    discovery.state().inbox.set(
                        &incoming.id,
                        Outcome::Working("Accepted automatically".into()),
                    );
                    self.apps.auto_accepted = Some(incoming.question());
                }
                match job {
                    Ok(job) => self.apps.job = Some((job, Some(incoming.id))),
                    Err(reason) => discovery
                        .state()
                        .inbox
                        .set(&incoming.id, Outcome::Failed(reason.into())),
                }
            }
        }

        // Local confirmation before closing an application.
        if let Some(spec) = self.apps.confirm_relaunch.clone() {
            let mut answer = None;
            egui::Window::new(format!("Restart {}?", spec.name))
                .id(egui::Id::new("confirm-relaunch"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{} is running. Close it and start it again?",
                        spec.name
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("Restart").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            if let Some(yes) = answer {
                self.apps.confirm_relaunch = None;
                if yes && self.apps.job.is_none() {
                    let job = Job::relaunch(&spec, self.apps.backend.as_ref(), Instant::now());
                    self.apps.job = Some((job, None));
                }
            }
        }

        // Second, explicit confirmation before ending a process that did not close.
        if let Some((job, _)) = &mut self.apps.job
            && job.phase == Phase::AskTerminate
        {
            let mut answer = None;
            egui::Window::new(format!("End {}?", job.entry.name))
                .id(egui::Id::new("confirm-terminate"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "{} did not close within {} s. End it now and start it again?",
                        job.entry.name,
                        apps::CLOSE_TIMEOUT.as_secs()
                    ));
                    ui.horizontal(|ui| {
                        if ui.button("End and restart").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            match answer {
                Some(true) => job.terminate_confirmed(self.apps.backend.as_ref()),
                Some(false) => job.cancel(),
                None => {}
            }
        }

        // Confirmation before asking another machine.
        if let Some((request, title)) = self.apps.remote_confirm.take() {
            let mut answer = None;
            egui::Window::new("Ask another machine")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let name = &request.name;
                    ui.label(if request.relaunch {
                        format!("Ask {title} to close and restart {name}?")
                    } else {
                        format!("Ask {title} to start {name}?")
                    });
                    ui.label(
                        egui::RichText::new(
                            "Someone at that computer must accept within 30 s, unless it \
                             accepts these requests without asking.",
                        )
                        .color(MUTED),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Send request").clicked() {
                            answer = Some(true);
                        }
                        if ui.button("Cancel").clicked() {
                            answer = Some(false);
                        }
                    });
                });
            match answer {
                Some(true) if self.apps.remote.is_none() => self.send_remote(&request, title),
                Some(_) => {}
                None => self.apps.remote_confirm = Some((request, title)),
            }
        }

        // Progress of a request sent to another machine.
        if let Some((title, progress)) = &self.apps.remote {
            let (outcome, finished) = progress
                .lock()
                .map(|p| p.clone())
                .unwrap_or((Outcome::Failed("internal error".into()), true));
            let mut close = false;
            egui::Window::new(format!("Request to {title}"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -16.0])
                .show(ctx, |ui| {
                    let color = match outcome {
                        Outcome::Done(_) => GOOD,
                        Outcome::Refused(_) | Outcome::Failed(_) | Outcome::Unknown(_) => WARNING,
                        _ => MUTED,
                    };
                    ui.label(egui::RichText::new(outcome.label()).color(color));
                    if finished && ui.button("Close").clicked() {
                        close = true;
                    }
                });
            if close {
                self.apps.remote = None;
            }
        }
        if active {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manage_window_adds_locates_and_removes_applications() {
        let dir = std::env::temp_dir().join(format!("stage-info-manage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("stage-info.json");
        let config = crate::config::Config {
            sharing: false,
            ..crate::config::Config::default()
        };
        let mut app = App::new(Ok(config), Some(path.clone()), false);
        let ctx = egui::Context::default();
        let frame = |app: &mut App| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 700.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| app.manage_window(ctx));
            assert!(!output.shapes.is_empty());
        };
        app.open_manage();
        frame(&mut app);

        assert!(app.add_app().is_err(), "a name is needed");
        app.apps.new_app.name = "Millumin".into();
        app.apps.new_app.process = "Millumin.exe".into();
        app.add_app().unwrap();
        assert!(app.apps.new_app.name.is_empty(), "form cleared");
        assert!(app.set_app_path("vlc", "\"D:\\Tools\\vlc.exe\"").is_ok());
        assert_eq!(
            app.config.app_setting("vlc").path.as_deref(),
            Some("D:\\Tools\\vlc.exe")
        );
        app.config.app_setting("zoom").monitor = false;
        app.applications_changed();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("custom-millumin") && saved.contains("vlc.exe"));
        let specs = app.app_specs();
        assert!(specs.iter().any(|s| s.id == "custom-millumin" && s.custom));
        app.open_manage();
        frame(&mut app);

        // Clearing a location drops entries that only repeat the defaults.
        app.set_app_path("vlc", "  ").unwrap();
        app.applications_changed();
        assert!(app.config.applications.iter().all(|a| a.id != "vlc"));
        assert!(app.config.applications.iter().any(|a| a.id == "zoom"));

        // Remote machines only see a launchable list when allowed (and on Windows).
        app.config.allow_remote_launch = true;
        let shared = app.shared_snapshot(&crate::model::Snapshot::default());
        assert_eq!(shared.launchable.is_empty(), !apps::LAUNCH_SUPPORTED);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launch_requests_are_accepted_without_asking_only_when_chosen() {
        let config = crate::config::Config {
            sharing: false,
            allow_remote_launch: true,
            ..crate::config::Config::default()
        };
        let mut app = App::new(Ok(config), None, false);
        let launch = |id: &str| Action::AppLaunch {
            app: id.into(),
            name: id.into(),
            relaunch: true,
        };
        let pvm = launch(apps::PPT_VIDEO_MONITOR);
        assert!(!app.auto_accepts(&pvm), "asks by default");
        app.config.app_setting(apps::PPT_VIDEO_MONITOR).auto_accept = true;
        assert_eq!(app.auto_accepts(&pvm), apps::LAUNCH_SUPPORTED);
        // Not for an application that may not be started, nor for other requests.
        app.config.app_setting("vlc").auto_accept = true;
        assert!(!app.auto_accepts(&launch("vlc")));
        app.config.auto_accept_remote_launch = true;
        assert!(!app.auto_accepts(&launch("vlc")));
        app.config.app_setting("vlc").launch = Some(true);
        assert_eq!(app.auto_accepts(&launch("vlc")), apps::LAUNCH_SUPPORTED);
        let ipv4 = Action::Ipv4Change {
            if_index: 1,
            adapter: "Ethernet".into(),
            settings: crate::platform::net_change::parse_form(true, "", "", "", "").unwrap(),
        };
        assert!(!app.auto_accepts(&ipv4));
        // Off with remote launch off, and never with example data.
        app.config.allow_remote_launch = false;
        assert!(!app.auto_accepts(&pvm));
        app.config.allow_remote_launch = true;
        app.demo = true;
        assert!(!app.auto_accepts(&pvm));
    }

    #[test]
    fn job_phases_map_to_requester_outcomes() {
        let entry = apps::AppSpec::from_entry(apps::entry(apps::PPT_VIDEO_MONITOR).unwrap());
        let mut job = Job {
            entry,
            phase: Phase::Closing {
                until: Instant::now(),
            },
        };
        assert!(matches!(outcome_for(&job), Outcome::Working(_)));
        job.phase = Phase::AskTerminate;
        assert!(outcome_for(&job).label().contains("confirmation there"));
        job.phase = Phase::Started("/x".into());
        assert!(matches!(outcome_for(&job), Outcome::Done(_)));
        job.phase = Phase::Failed("no".into());
        assert_eq!(outcome_for(&job), Outcome::Failed("no".into()));
        job.phase = Phase::Cancelled;
        assert!(matches!(outcome_for(&job), Outcome::Refused(_)));
    }
}
