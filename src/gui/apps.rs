//! Show applications: the local list with launch/relaunch of PowerPoint Video
//! Monitor, the consent dialog for requests from other machines, and the
//! progress of requests sent to them. Nothing here blocks the window: native
//! calls are short process-table reads, and network requests run on a worker.
use super::{ACCENT, App, GOOD, MUTED, WARNING, collection_heading, unavailable_card};
use crate::{
    discovery::{
        self,
        requests::{self, Action, Outcome},
    },
    model::{AppHealth, RunningApp},
    platform::apps::{self, Backend, Job, Phase},
};
use eframe::egui;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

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
    confirm_relaunch: bool,
    /// Machine id, title and whether to restart, awaiting local confirmation.
    remote_confirm: Option<(String, String, bool)>,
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
            confirm_relaunch: false,
            remote_confirm: None,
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

    /// Local list (Overview): running applications, launch buttons, settings.
    pub(super) fn applications_section(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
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
        if apps::LAUNCH_SUPPORTED || self.demo {
            let running = self
                .snapshot
                .applications()
                .iter()
                .any(|a| a.id == apps::PPT_VIDEO_MONITOR);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let busy = self.apps.job.is_some();
                let enabled = !busy && !self.demo;
                let label = if running {
                    "Restart PowerPoint Video Monitor…"
                } else {
                    "Start PowerPoint Video Monitor"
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
                        self.apps.confirm_relaunch = true;
                    } else {
                        let entry = apps::entry(apps::PPT_VIDEO_MONITOR).expect("in catalog");
                        self.apps.job =
                            Some((Job::launch(entry, self.apps.backend.as_ref()), None));
                    }
                }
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
        }
        ui.add_space(4.0);
        let mut changed = false;
        if apps::LAUNCH_SUPPORTED || self.demo {
            changed |= ui
                .checkbox(
                    &mut self.config.allow_remote_launch,
                    "Let other machines ask to start or restart PowerPoint Video Monitor here",
                )
                .on_hover_text(
                    "Off by default. Each request still needs someone here to accept it.",
                )
                .changed();
        }
        changed |= ui
            .checkbox(
                &mut self.config.share_app_titles,
                "Share open presentation names with other machines",
            )
            .changed();
        if changed {
            self.save_config();
            if let Some(discovery) = &self.discovery {
                discovery.set_capabilities(self.capabilities());
                if let Some(live) = &self.live {
                    discovery.set_snapshot(&self.shared_snapshot(live));
                }
            }
        }
    }

    /// The reading other machines receive: titles only when opted in.
    pub(super) fn shared_snapshot(&self, live: &crate::model::Snapshot) -> crate::model::Snapshot {
        if self.config.share_app_titles {
            live.clone()
        } else {
            live.clone().without_app_titles()
        }
    }

    /// Ask another machine to start or restart PowerPoint Video Monitor.
    pub(super) fn request_remote_launch(&mut self, id: String, relaunch: bool) {
        let title = self
            .rows()
            .into_iter()
            .find(|r| r.id == id)
            .map_or_else(|| id.clone(), |r| r.title().to_string());
        self.apps.remote_confirm = Some((id, title, relaunch));
    }

    fn send_remote(&mut self, id: &str, title: String, relaunch: bool) {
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
                let line = requests::app_launch_line(
                    &request_id,
                    apps::PPT_VIDEO_MONITOR,
                    relaunch,
                    &local,
                );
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
            let mut decision = None;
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
                && let Action::AppLaunch { app, relaunch } = &incoming.action
            {
                {
                    let backend = self.apps.backend.as_ref();
                    let job = match apps::entry(app) {
                        _ if self.apps.job.is_some() => None,
                        Some(entry) if *relaunch => {
                            Some(Job::relaunch(entry, backend, Instant::now()))
                        }
                        Some(entry) => Some(Job::launch(entry, backend)),
                        None => None,
                    };
                    match job {
                        Some(job) => self.apps.job = Some((job, Some(incoming.id))),
                        None => discovery.state().inbox.set(
                            &incoming.id,
                            Outcome::Failed("busy with another launch".into()),
                        ),
                    }
                }
            }
        }

        // Local confirmation before closing PowerPoint Video Monitor.
        if self.apps.confirm_relaunch {
            let mut answer = None;
            egui::Window::new("Restart PowerPoint Video Monitor?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("PowerPoint Video Monitor is running. Close it and start it again?");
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
                self.apps.confirm_relaunch = false;
                if yes && self.apps.job.is_none() {
                    let entry = apps::entry(apps::PPT_VIDEO_MONITOR).expect("in catalog");
                    let job = Job::relaunch(entry, self.apps.backend.as_ref(), Instant::now());
                    self.apps.job = Some((job, None));
                }
            }
        }

        // Second, explicit confirmation before ending a process that did not close.
        if let Some((job, _)) = &mut self.apps.job
            && job.phase == Phase::AskTerminate
        {
            let mut answer = None;
            egui::Window::new("End PowerPoint Video Monitor?")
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
        if let Some((id, title, relaunch)) = self.apps.remote_confirm.clone() {
            let mut answer = None;
            egui::Window::new("Ask another machine")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(if relaunch {
                        format!("Ask {title} to close and restart PowerPoint Video Monitor?")
                    } else {
                        format!("Ask {title} to start PowerPoint Video Monitor?")
                    });
                    ui.label(
                        egui::RichText::new("Someone at that computer must accept within 30 s.")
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
            if let Some(yes) = answer {
                self.apps.remote_confirm = None;
                if yes && self.apps.remote.is_none() {
                    self.send_remote(&id, title, relaunch);
                }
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
    fn job_phases_map_to_requester_outcomes() {
        let entry = apps::entry(apps::PPT_VIDEO_MONITOR).unwrap();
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
