//! Remote IPv4 change: the requester's dialog and progress, and the target's
//! worker that applies, waits for confirmation and rolls back. The target
//! never applies anything without local consent (the shared request inbox),
//! and all native work runs on worker threads.
use super::{App, GOOD, MUTED, WARNING, apps::Progress, banner};
use crate::{
    discovery::{
        self,
        requests::{self, Action, Incoming, Outcome},
    },
    model::Snapshot,
    platform::net_change::{self, Change, ChangePhase, Ipv4Settings, Warnings},
};
use eframe::egui;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// A change running on this computer: its message, whether it ended, and
/// whether restoring failed (shown until dismissed).
type TargetStatus = Arc<Mutex<(String, bool, bool)>>;

struct TargetRun {
    status: TargetStatus,
    /// Keep the change now (local "Keep" click).
    keep: Arc<AtomicBool>,
    /// Undo now (local click or closing).
    undo: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

/// The requester's form.
struct Form {
    peer: String,
    title: String,
    port: u16,
    /// Eligible adapters: index, name, current settings label.
    adapters: Vec<(u32, String, String)>,
    selected: usize,
    dhcp: bool,
    address: String,
    prefix: String,
    gateway: String,
    dns: String,
    understood: bool,
}

#[derive(Default)]
pub(super) struct NetChangeUi {
    form: Option<Form>,
    target: Option<TargetRun>,
    /// Request sent to another machine; the manual address to add if kept.
    remote: Option<(String, Progress, Option<String>)>,
    /// Result of restoring a journal at start-up: text, failed.
    pub(super) start_notice: Option<(String, bool)>,
}

fn outcome_of(change: &Change, now: Instant) -> Outcome {
    let message = change.message(now);
    match change.phase {
        ChangePhase::Confirming { .. } => Outcome::Working(message),
        ChangePhase::Kept => Outcome::Done(message),
        _ => Outcome::Failed(message),
    }
}

/// Whether `id` may be offered "Change IP address…".
pub(super) fn plausible(
    identity: &crate::discovery::Identity,
    snapshot: Option<&Snapshot>,
) -> bool {
    identity.offers(net_change::CAPABILITY)
        && identity.os == "windows"
        && snapshot.is_some_and(|s| s.networks().iter().any(net_change::eligible))
}

impl App {
    /// At start-up, before anything else: undo a change that was never confirmed.
    pub(super) fn restore_network_journal(&mut self) {
        if self.demo {
            return;
        }
        let Some(backend) = net_change::backend() else {
            return;
        };
        let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        else {
            return;
        };
        let journal = net_change::journal_path(&dir);
        self.net.start_notice =
            net_change::restore_on_start(backend.as_ref(), &journal).map(|result| match result {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            });
    }

    /// Network changes this machine accepts now: setting on, elevated, Windows.
    pub(super) fn network_change_offered(&self) -> bool {
        net_change::SUPPORTED
            && self.config.allow_remote_network_changes
            && !self.demo
            && net_change::elevated()
    }

    /// Network tab: the opt-in for changes requested by other machines.
    pub(super) fn network_change_setting(&mut self, ui: &mut egui::Ui) {
        if !net_change::SUPPORTED && !self.demo {
            return;
        }
        ui.add_space(12.0);
        let changed = ui
            .checkbox(
                &mut self.config.allow_remote_network_changes,
                "Let other machines ask to change this computer's IP addresses",
            )
            .on_hover_text(
                "Off by default. Each request still needs someone here to accept it, and is undone unless confirmed.",
            )
            .changed();
        if self.config.allow_remote_network_changes && !net_change::elevated() {
            ui.label(
                egui::RichText::new(
                    "Not offered yet: start Stage Info as administrator (right-click, Run as administrator).",
                )
                .color(WARNING),
            );
        }
        if changed {
            self.save_config();
            if let Some(discovery) = &self.discovery {
                discovery.set_capabilities(self.capabilities());
            }
        }
    }

    pub(super) fn network_notices(&mut self, ui: &mut egui::Ui) {
        if let Some((text, failed)) = &self.net.start_notice {
            let (title, color) = if *failed {
                ("NETWORK CHANGE NOT UNDONE", WARNING)
            } else {
                ("NETWORK CHANGE UNDONE", MUTED)
            };
            banner(ui, color, title, text);
            if ui.small_button("Dismiss").clicked() {
                self.net.start_notice = None;
            }
        }
    }

    /// Consent was given: journal, apply, and wait for confirmation on a worker.
    pub(super) fn start_ipv4_change(&mut self, incoming: Incoming) {
        let Some(discovery) = &self.discovery else {
            return;
        };
        let reporter = discovery.reporter();
        let Action::Ipv4Change {
            if_index,
            adapter,
            settings,
        } = incoming.action
        else {
            return;
        };
        let (Some(backend), Some(dir)) = (
            net_change::backend(),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(std::path::Path::to_path_buf)),
        ) else {
            reporter.set(&incoming.id, Outcome::Failed("not supported here".into()));
            return;
        };
        if self.net.target.as_ref().is_some_and(|t| t.worker.is_some()) {
            reporter.set(
                &incoming.id,
                Outcome::Failed("another change is in progress".into()),
            );
            return;
        }
        // DHCP: the new address is unknown in advance; any address counts.
        let confirm_on = settings.primary().unwrap_or(Ipv4Addr::UNSPECIFIED);
        let confirmed = discovery.expect_ipv4_confirm(&incoming.id, confirm_on);
        let status: TargetStatus =
            Arc::new(Mutex::new((format!("Changing {adapter}…"), false, false)));
        let keep = Arc::new(AtomicBool::new(false));
        let undo = Arc::new(AtomicBool::new(false));
        let (worker_status, worker_keep, worker_undo) =
            (Arc::clone(&status), Arc::clone(&keep), Arc::clone(&undo));
        let id = incoming.id;
        let journal = net_change::journal_path(&dir);
        let worker = std::thread::Builder::new()
            .name("stage-info-ipv4-change".into())
            .spawn(move || {
                run_change(
                    backend.as_ref(),
                    &journal,
                    (if_index, &adapter, settings),
                    (&confirmed, &worker_keep, &worker_undo),
                    |change: &Change, now| {
                        reporter.set(&id, outcome_of(change, now));
                        if let Ok(mut s) = worker_status.lock() {
                            *s = (
                                change.message(now),
                                change.finished(),
                                matches!(change.phase, ChangePhase::RestoreFailed { .. }),
                            );
                        }
                    },
                );
            })
            .ok();
        self.net.target = Some(TargetRun {
            status,
            keep,
            undo,
            worker,
        });
    }

    /// Closing: undo an unconfirmed change and wait for the restore.
    pub(super) fn undo_network_change(&mut self) {
        if let Some(target) = &mut self.net.target {
            target.undo.store(true, Ordering::Relaxed);
            if let Some(worker) = target.worker.take() {
                let _ = worker.join();
            }
        }
    }

    pub(super) fn open_change_form(&mut self, peer: &str) {
        let Some(discovery) = &self.discovery else {
            return;
        };
        let state = discovery.state();
        let Some(found) = state.peers.get(peer) else {
            return;
        };
        let adapters: Vec<(u32, String, String)> = found
            .details
            .iter()
            .flat_map(Snapshot::networks)
            .filter(|n| net_change::eligible(n))
            .filter_map(|n| {
                Some((
                    n.if_index?,
                    n.name.clone(),
                    net_change::settings_of(n).label(),
                ))
            })
            .collect();
        let title = if found.identity.role.is_empty() {
            found.identity.name.clone()
        } else {
            found.identity.role.clone()
        };
        let port = found.identity.port;
        drop(state);
        if adapters.is_empty() {
            return;
        }
        self.net.form = Some(Form {
            peer: peer.to_string(),
            title,
            port,
            adapters,
            selected: 0,
            dhcp: false,
            address: String::new(),
            prefix: "24".into(),
            gateway: String::new(),
            dns: String::new(),
            understood: false,
        });
    }

    fn change_warnings(&self, form: &Form, settings: &Ipv4Settings) -> Warnings {
        let Some(discovery) = &self.discovery else {
            return Warnings::default();
        };
        let state = discovery.state();
        let Some(target) = state.peers.get(&form.peer).and_then(|p| p.details.as_ref()) else {
            return Warnings::default();
        };
        let machines: Vec<(String, Vec<IpAddr>)> = state
            .peers
            .values()
            .filter(|p| p.identity.id != form.peer)
            .map(|p| {
                let mut ips = p.identity.addresses.clone();
                ips.extend(p.details.iter().flat_map(|d| {
                    d.networks()
                        .iter()
                        .flat_map(|n| n.addresses.iter().map(|a| a.ip))
                        .collect::<Vec<_>>()
                }));
                (p.identity.name.clone(), ips)
            })
            .collect();
        let local = self.live.clone().unwrap_or_default();
        net_change::warnings(
            settings,
            target,
            form.adapters[form.selected].0,
            &machines,
            &local,
        )
    }

    fn send_change(&mut self, form: &Form, settings: Ipv4Settings, lose_contact: bool) {
        let Some(discovery) = &self.discovery else {
            return;
        };
        let reporter = discovery.reporter();
        let local = discovery.local();
        let targets = discovery
            .state()
            .peers
            .get(&form.peer)
            .map(discovery::Peer::targets)
            .unwrap_or_default();
        let (if_index, adapter, _) = form.adapters[form.selected].clone();
        let port = form.port;
        let peer = form.peer.clone();
        let new_target = settings
            .primary()
            .map(|ip| SocketAddr::new(IpAddr::V4(ip), port));
        let progress: Progress = Arc::new(Mutex::new((Outcome::Working("Sending…".into()), false)));
        let worker = Arc::clone(&progress);
        let spawned = std::thread::Builder::new()
            .name("stage-info-ipv4-request".into())
            .spawn(move || {
                let set = |outcome: Outcome| {
                    let finished = outcome.finished();
                    if let Ok(mut slot) = worker.lock() {
                        *slot = (outcome, finished);
                    }
                    finished
                };
                let id = requests::new_request_id();
                let line = requests::ipv4_change_line(&id, if_index, &adapter, &settings, &local);
                let mut outcome = match discovery::ask(&targets, &line) {
                    Ok(reply) => Outcome::from_reply(&reply),
                    Err(error) => Outcome::Failed(error),
                };
                // Consent (up to 60 s) and applying, polled on the old address.
                let deadline = Instant::now() + requests::IPV4_CONSENT_TIMEOUT + Duration::from_secs(15);
                while outcome == Outcome::WaitingConsent && Instant::now() < deadline {
                    set(outcome.clone());
                    std::thread::sleep(Duration::from_secs(1));
                    if let Ok(reply) = discovery::ask(&targets, &requests::status_query_line(&id)) {
                        outcome = Outcome::from_reply(&reply);
                    }
                }
                if set(outcome.clone()) {
                    return;
                }
                // Confirm over the new address until kept or rolled back.
                let deadline = Instant::now() + net_change::CONFIRM_WINDOW + Duration::from_secs(10);
                while Instant::now() < deadline {
                    let candidates = match new_target {
                        Some(address) => vec![address],
                        None => reporter.peer_targets(&peer),
                    };
                    if let Ok(reply) = discovery::ask(&candidates, &requests::ipv4_confirm_line(&id)) {
                        outcome = Outcome::from_reply(&reply);
                        if set(outcome.clone()) {
                            return;
                        }
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                set(Outcome::Unknown(
                    "the machine could not be reached over its new address; it undoes the change by itself".into(),
                ));
            });
        if spawned.is_err() {
            return;
        }
        let manual = (lose_contact && new_target.is_some())
            .then(|| new_target.map(|a| a.to_string()))
            .flatten();
        self.net.remote = Some((form.title.clone(), progress, manual));
    }

    /// Every frame: the form, the target's status window, the requester's progress.
    pub(super) fn network_change_frame(&mut self, ctx: &egui::Context) {
        let mut active = false;

        if let Some(mut form) = self.net.form.take() {
            active = true;
            let mut open = true;
            let mut send = None;
            egui::Window::new(format!("Change IP address on {}", form.title))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    egui::ComboBox::from_label("Adapter")
                        .selected_text(form.adapters[form.selected].1.clone())
                        .show_ui(ui, |ui| {
                            for (index, (_, name, _)) in form.adapters.iter().enumerate() {
                                ui.selectable_value(&mut form.selected, index, name);
                            }
                        });
                    ui.label(
                        egui::RichText::new(format!("Now: {}", form.adapters[form.selected].2))
                            .color(MUTED),
                    );
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut form.dhcp, false, "Fixed address");
                        ui.radio_value(&mut form.dhcp, true, "Use DHCP");
                    });
                    if !form.dhcp {
                        egui::Grid::new("ipv4-form").num_columns(2).show(ui, |ui| {
                            for (label, value, hint) in [
                                ("Address", &mut form.address, "10.0.0.12"),
                                ("Prefix or mask", &mut form.prefix, "24"),
                                ("Gateway (optional)", &mut form.gateway, "10.0.0.1"),
                                ("DNS (optional, up to 2)", &mut form.dns, "10.0.0.53"),
                            ] {
                                ui.label(label);
                                ui.add(egui::TextEdit::singleline(value).hint_text(hint));
                                ui.end_row();
                            }
                        });
                    }
                    let parsed = net_change::parse_form(
                        form.dhcp,
                        &form.address,
                        &form.prefix,
                        &form.gateway,
                        &form.dns,
                    );
                    match &parsed {
                        Err(error) => {
                            ui.label(egui::RichText::new(error).color(WARNING));
                        }
                        Ok(settings) => {
                            let warnings = self.change_warnings(&form, settings);
                            if let Some(owner) = &warnings.in_use_by {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "That address is already used by {owner}."
                                    ))
                                    .color(WARNING),
                                );
                            }
                            if warnings.lose_contact {
                                ui.label(egui::RichText::new(
                                    "This computer will lose contact with it; the change will be rolled back unless the target confirms its connection.",
                                ).color(WARNING));
                            }
                            if warnings.any() {
                                ui.checkbox(&mut form.understood, "I understand, send anyway");
                            }
                            ui.label(
                                egui::RichText::new(
                                    "Someone at that computer must accept within 60 s. It undoes the change by itself unless this computer reaches it on the new address within 60 s.",
                                )
                                .color(MUTED),
                            );
                            let ready = !warnings.any() || form.understood;
                            if ui.add_enabled(ready, egui::Button::new("Send request")).clicked() {
                                send = Some((settings.clone(), warnings.lose_contact));
                            }
                        }
                    }
                });
            if let Some((settings, lose_contact)) = send {
                self.send_change(&form, settings, lose_contact);
            } else if open {
                self.net.form = Some(form);
            }
        }

        if let Some(target) = &self.net.target {
            active = true;
            let (message, finished, failed) = target
                .status
                .lock()
                .map(|s| s.clone())
                .unwrap_or_else(|_| ("internal error".into(), true, true));
            let mut dismiss = false;
            egui::Window::new("Network change on this computer")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_TOP, [0.0, 40.0])
                .show(ctx, |ui| {
                    let color = if failed {
                        WARNING
                    } else if finished {
                        GOOD
                    } else {
                        MUTED
                    };
                    ui.label(egui::RichText::new(&message).color(color));
                    ui.horizontal(|ui| {
                        if !finished {
                            if ui.button("Keep it now").clicked() {
                                target.keep.store(true, Ordering::Relaxed);
                            }
                            if ui.button("Undo now").clicked() {
                                target.undo.store(true, Ordering::Relaxed);
                            }
                        } else if ui.button("Close").clicked() {
                            dismiss = true;
                        }
                    });
                });
            if dismiss {
                if let Some(mut target) = self.net.target.take()
                    && let Some(worker) = target.worker.take()
                {
                    let _ = worker.join();
                }
                self.refresh();
            }
        }

        if let Some((title, progress, manual)) = &self.net.remote {
            active = true;
            let (outcome, finished) = progress
                .lock()
                .map(|p| p.clone())
                .unwrap_or((Outcome::Failed("internal error".into()), true));
            let mut close = false;
            egui::Window::new(format!("IP change on {title}"))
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
                if let (Outcome::Done(_), Some(address)) = (&outcome, manual) {
                    let added = self.discovery.as_ref().map(|d| d.add_manual(address));
                    if let Some(Ok(text)) = added {
                        self.config.manual_peers.push(text);
                        self.save_config();
                    }
                }
                self.net.remote = None;
            }
        }
        if active {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

/// The target's loop: begin, then tick until kept or restored.
fn run_change(
    backend: &dyn net_change::NetBackend,
    journal: &std::path::Path,
    (if_index, adapter, settings): (u32, &str, Ipv4Settings),
    (confirmed, keep, undo): (&AtomicBool, &AtomicBool, &AtomicBool),
    mut report: impl FnMut(&Change, Instant),
) {
    let mut change = Change::begin(
        backend,
        journal,
        if_index,
        adapter,
        settings,
        Instant::now(),
    );
    loop {
        let now = Instant::now();
        if confirmed.load(Ordering::Relaxed) || keep.load(Ordering::Relaxed) {
            change.confirm();
        }
        if undo.load(Ordering::Relaxed) {
            change.abort(backend, "undone at this computer");
        }
        change.tick(backend, now);
        report(&change, now);
        if change.finished() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake(RefCell<Vec<Ipv4Settings>>);

    impl net_change::NetBackend for Fake {
        fn read(&self, _: u32) -> Result<Ipv4Settings, String> {
            Ok(net_change::parse_form(false, "192.0.2.10", "24", "", "").unwrap())
        }
        fn apply(&self, _: u32, settings: &Ipv4Settings) -> Result<(), String> {
            self.0.borrow_mut().push(settings.clone());
            Ok(())
        }
        fn link_up(&self, _: u32) -> bool {
            true
        }
    }

    #[test]
    fn target_loop_keeps_on_confirmation_and_restores_on_undo() {
        let dir = std::env::temp_dir().join(format!("stage-info-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = net_change::journal_path(&dir);
        let settings = net_change::parse_form(false, "10.0.0.12", "24", "", "").unwrap();
        for (confirm, expected) in [(true, "kept"), (false, "restored")] {
            let fake = Fake(RefCell::new(Vec::new()));
            let flag = AtomicBool::new(confirm);
            let undo = AtomicBool::new(!confirm);
            let mut last = String::new();
            run_change(
                &fake,
                &journal,
                (12, "Ethernet", settings.clone()),
                (&flag, &AtomicBool::new(false), &undo),
                |change, now| last = change.message(now),
            );
            assert!(last.contains(expected), "{last}");
            assert!(!journal.exists());
        }
        std::fs::remove_dir_all(&dir).unwrap();
        let now = Instant::now();
        let fake = Fake(RefCell::new(Vec::new()));
        let change = Change::begin(
            &fake,
            &std::path::PathBuf::from("/nonexistent/j.json"),
            1,
            "E",
            settings,
            now,
        );
        assert!(matches!(outcome_of(&change, now), Outcome::Failed(_)));
    }

    #[test]
    fn offered_only_for_windows_machines_with_eligible_adapters() {
        let snapshot = crate::model::demo();
        let mut identity = crate::discovery::Identity {
            os: "windows".into(),
            capabilities: vec![net_change::CAPABILITY.into()],
            ..crate::discovery::Identity::default()
        };
        assert!(plausible(&identity, Some(&snapshot)));
        assert!(!plausible(&identity, None));
        identity.os = "linux".into();
        assert!(!plausible(&identity, Some(&snapshot)));
        identity.os = "windows".into();
        identity.capabilities.clear();
        assert!(!plausible(&identity, Some(&snapshot)));
    }
}
