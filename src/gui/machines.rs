//! Other Stage Info machines: list, health of each discovery channel, manual
//! addresses and a details window. Everything here is optional; nothing in it
//! can delay or block the rest of the window.
use super::{
    ACCENT, Actions, App, BORDER, CopyRequest, GOOD, MUTED, PANEL, WARNING, ago, banner, card,
    collection_heading, detail_grid, display_card, empty_card, network_list, pill, section_heading,
};
use crate::{
    discovery::{Channel, Health, Identity, PeerStatus, requests},
    model::{self, AppHealth, Snapshot},
    platform::apps,
    report,
};
use eframe::egui;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct MachinesUi {
    manual_input: String,
    add_error: Option<String>,
    pub(super) details_open: Option<String>,
    show_disconnected: bool,
}

/// One machine as the window shows it, copied out of the shared state.
#[derive(Clone)]
pub(super) struct Row {
    pub(super) id: String,
    identity: Identity,
    status: PeerStatus,
    channels: Vec<Channel>,
    last_seen: Option<Duration>,
    /// Short summaries of the last shared reading; `None` until one arrives.
    summary: Option<Summary>,
    details_error: Option<String>,
    /// Received values that were not understood (see [`NOT_UNDERSTOOD`]).
    dropped: usize,
    /// "Change IP address…" is plausible for this machine.
    can_change_ip: bool,
}

/// Quiet note for a machine whose details were partly not understood.
const NOT_UNDERSTOOD: &str = "Some details from this machine were not understood: newer version?";

/// What a machine card shows from the machine's shared reading.
#[derive(Clone, Debug, Default, PartialEq)]
struct Summary {
    /// `adapter: 192.0.2.10/24` for connected adapters with IPv4.
    networks: Vec<String>,
    /// One line per output, and whether its desktop and signal differ.
    displays: Vec<(String, bool)>,
    /// Why a section is missing there, e.g. "Displays unavailable: …".
    notes: Vec<String>,
    /// Running show applications: chip text, and whether its health check fails.
    apps: Vec<(String, bool)>,
    /// Applications that machine lets others start: id, name, running now.
    launchable: Vec<(String, String, bool)>,
}

fn summarize(snapshot: &Snapshot) -> Summary {
    let mut summary = Summary::default();
    match &snapshot.networks {
        Ok(networks) => {
            for network in networks.iter().filter(|n| n.is_prominent()) {
                let addresses: Vec<String> = network
                    .ipv4()
                    .map(|a| format!("{}/{}", a.ip, a.prefix()))
                    .collect();
                if !addresses.is_empty() {
                    summary
                        .networks
                        .push(format!("{}: {}", network.name, addresses.join(", ")));
                }
            }
        }
        Err(error) => summary.notes.push(format!("Network unavailable: {error}")),
    }
    match &snapshot.displays {
        Ok(displays) => {
            for display in displays {
                let mut line = format!("{}: ", display.name);
                match (display.desktop, display.signal) {
                    (Some(desktop), Some(signal)) if display.differs() => {
                        line.push_str(&format!("desktop {desktop}, signal {signal}"));
                    }
                    (_, Some(signal)) => line.push_str(&signal.to_string()),
                    (Some(desktop), None) => line.push_str(&format!("desktop {desktop}")),
                    (None, None) => line.push_str("size unavailable"),
                }
                if let Some(timing) = display.timing_label() {
                    line.push_str(&format!(" · {timing}"));
                }
                summary.displays.push((line, display.differs()));
            }
            if displays.is_empty() {
                summary.displays.push(("No active displays".into(), false));
            }
        }
        Err(error) => summary.notes.push(format!("Displays unavailable: {error}")),
    }
    let running = |id: &str| snapshot.applications().iter().any(|a| a.id == id);
    summary.launchable = snapshot
        .launchable
        .iter()
        .filter(|a| !a.id.is_empty())
        .take(apps::MAX_APPS)
        .map(|a| {
            let name = if a.name.trim().is_empty() {
                &a.id
            } else {
                &a.name
            };
            (a.id.clone(), name.clone(), running(&a.id))
        })
        .collect();
    for app in snapshot.applications() {
        let text = match (&app.health, &app.health_detail) {
            (Some(AppHealth::Answering), _) => format!("{} ✔", app.label()),
            (Some(AppHealth::NotAnswering), Some(detail)) => {
                format!("{}: running, {detail}", app.label())
            }
            _ => app.label().to_string(),
        };
        summary.apps.push((text, app.unhealthy()));
    }
    summary
}

impl Row {
    /// Applications that may be started or restarted there (id, name,
    /// running): online, and remote launch enabled on that machine. Machines
    /// before protocol 2 minor 3 do not list them; they offer only
    /// PowerPoint Video Monitor.
    fn remote_apps(&self) -> Vec<(String, String, bool)> {
        if self.status != PeerStatus::Online || !self.identity.offers(requests::APP_LAUNCH) {
            return Vec::new();
        }
        let Some(summary) = &self.summary else {
            return Vec::new();
        };
        if !summary.launchable.is_empty() {
            return summary.launchable.clone();
        }
        if self.identity.minor < 3 {
            let running = summary
                .apps
                .iter()
                .any(|(text, _)| text.starts_with("PowerPoint Video Monitor"));
            return vec![(
                apps::PPT_VIDEO_MONITOR.to_string(),
                "PowerPoint Video Monitor".to_string(),
                running,
            )];
        }
        Vec::new()
    }

    pub(super) fn title(&self) -> &str {
        if self.identity.role.is_empty() {
            &self.identity.name
        } else {
            &self.identity.role
        }
    }

    fn first_ip(&self) -> Option<String> {
        self.identity.addresses.first().map(ToString::to_string)
    }
}

/// One word for every discovery channel together, a short detail and its color.
fn overall_health(health: &[(Channel, Health)]) -> (&'static str, String, egui::Color32) {
    let count = |f: fn(&Health) -> bool| health.iter().filter(|(_, h)| f(h)).count();
    let total = health.len();
    let working = count(|h| matches!(h, Health::Working(_)));
    let starting = count(|h| matches!(h, Health::Starting));
    let degraded = count(|h| matches!(h, Health::Degraded(_)));
    let failed = count(|h| matches!(h, Health::Failed(_)));
    if starting == total || (working == 0 && degraded == 0 && starting > 0) {
        ("Starting", String::new(), MUTED)
    } else if failed + degraded == 0 {
        let detail = if starting > 0 {
            "some ways still starting"
        } else {
            ""
        };
        ("Working", detail.into(), GOOD)
    } else if working + degraded == 0 {
        ("Not working", "Full info shows why".into(), WARNING)
    } else {
        (
            "Limited",
            format!("{working} of {total} ways work · Full info shows why"),
            WARNING,
        )
    }
}

fn status_color(status: PeerStatus) -> egui::Color32 {
    match status {
        PeerStatus::Online => GOOD,
        PeerStatus::ListedOnly => ACCENT,
        PeerStatus::NotResponding => WARNING,
        PeerStatus::Offline => MUTED,
    }
}

fn demo_rows() -> Vec<Row> {
    let make = |id: &str, name: &str, role: &str, ip: &str, status, seen: u64| Row {
        id: id.into(),
        identity: Identity {
            id: id.into(),
            name: name.into(),
            role: role.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            os: "windows".into(),
            port: 47474,
            addresses: vec![ip.parse().expect("demo address")],
            capabilities: if id == "demo1" {
                vec![requests::APP_LAUNCH.into()]
            } else {
                vec![]
            },
            ..Identity::default()
        },
        status,
        channels: if status == PeerStatus::Online {
            vec![Channel::Mdns, Channel::Broadcast, Channel::Direct]
        } else {
            vec![]
        },
        last_seen: Some(Duration::from_secs(seen)),
        summary: Some(summarize(&model::demo())),
        details_error: (status != PeerStatus::Online)
            .then(|| "no answer (offline, or blocked by a firewall)".into()),
        dropped: 0,
        can_change_ip: id == "demo1",
    };
    vec![
        make(
            "demo1",
            "EXAMPLE-PLAYBACK-1",
            "PowerPoint Main",
            "192.0.2.11",
            PeerStatus::Online,
            1,
        ),
        make(
            "demo2",
            "EXAMPLE-PLAYBACK-2",
            "PowerPoint Backup",
            "192.0.2.12",
            PeerStatus::Online,
            2,
        ),
        make(
            "demo3",
            "EXAMPLE-VIDEO-1",
            "PC Video 1",
            "192.0.2.21",
            PeerStatus::NotResponding,
            14,
        ),
        make(
            "demo4",
            "EXAMPLE-SPARE",
            "",
            "192.0.2.99",
            PeerStatus::Offline,
            400,
        ),
    ]
}

impl App {
    pub(super) fn rows(&self) -> Vec<Row> {
        if self.demo {
            return demo_rows();
        }
        let Some(discovery) = &self.discovery else {
            return Vec::new();
        };
        let state = discovery.state();
        let now = Instant::now();
        state
            .sorted_peers(now)
            .into_iter()
            .map(|peer| Row {
                id: peer.identity.id.clone(),
                identity: peer.identity.clone(),
                status: peer.status(now),
                channels: peer.recent_channels(now),
                last_seen: peer.last_seen().map(|at| now.saturating_duration_since(at)),
                summary: peer.details.as_ref().map(summarize),
                details_error: peer.details_error.clone(),
                dropped: peer.details_dropped,
                can_change_ip: peer.status(now) == PeerStatus::Online
                    && super::net_change::plausible(&peer.identity, peer.details.as_ref()),
            })
            .collect()
    }

    /// Reachable machines, for the tab label; `None` while sharing is off.
    pub(super) fn machines_online(&self) -> Option<usize> {
        (self.demo || self.discovery.is_some()).then(|| {
            self.rows()
                .iter()
                .filter(|r| matches!(r.status, PeerStatus::Online | PeerStatus::ListedOnly))
                .count()
        })
    }

    /// Compact list on the Overview: who is on the show network, at a glance.
    pub(super) fn machines_strip(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        if !self.demo && self.discovery.is_none() {
            return;
        }
        let rows = self.rows();
        ui.add_space(10.0);
        let online = rows
            .iter()
            .filter(|r| matches!(r.status, PeerStatus::Online | PeerStatus::ListedOnly))
            .count();
        collection_heading(ui, "OTHER MACHINES", Some(online));
        if rows.is_empty() {
            ui.label(egui::RichText::new("No other Stage Info machines found yet.").color(MUTED));
        }
        ui.horizontal_wrapped(|ui| {
            for row in &rows {
                let color = status_color(row.status);
                let response = egui::Frame::new()
                    .fill(color.gamma_multiply(0.10))
                    .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.7)))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(row.title()).size(16.0).strong());
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {}",
                                    row.status.label(),
                                    row.first_ip().unwrap_or_default()
                                ))
                                .size(11.0)
                                .color(color),
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_text("Click for everything this machine shares");
                if response.clicked() {
                    actions.open_details = Some(row.id.clone());
                }
                peer_menu(&response, row, actions);
            }
        });
        if ui
            .add(
                egui::Button::new(egui::RichText::new("Open the Machines tab").color(MUTED))
                    .frame(false),
            )
            .clicked()
        {
            actions.tab = Some(crate::config::Tab::Machines);
        }
    }

    pub(super) fn machines_tab(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        let rows = self.rows();
        let online = rows
            .iter()
            .filter(|r| matches!(r.status, PeerStatus::Online | PeerStatus::ListedOnly))
            .count();
        section_heading(
            ui,
            "MACHINES",
            &format!("Other Stage Info computers · {online} online"),
            "Found automatically on this network. Click or right-click a machine to see everything it shares.",
        );
        self.sharing_card(ui);
        if let Some(discovery) = &self.discovery {
            let incompatible: Vec<String> = discovery
                .state()
                .incompatible
                .iter()
                .map(|(ip, (name, protocol))| format!("{name} ({ip}, protocol {protocol})"))
                .collect();
            if !incompatible.is_empty() {
                banner(
                    ui,
                    WARNING,
                    "DIFFERENT STAGE INFO VERSION",
                    &format!(
                        "These machines run a Stage Info version that cannot exchange information with this one: {}. Use the same version everywhere.",
                        incompatible.join(", ")
                    ),
                );
            }
        }
        ui.add_space(6.0);
        if rows.is_empty() && (self.discovery.is_some() || self.demo) {
            empty_card(
                ui,
                "No other machines found yet",
                "Other computers appear here when they run Stage Info with sharing on, on the same network. \
                 Machines on another subnet or VLAN, or behind Wi-Fi client isolation, can still be added by IP address below. \
                 On Windows, allow Stage Info through the firewall when asked.",
            );
        }
        for row in &rows {
            peer_card(ui, row, actions);
        }
        self.channels_card(ui);
        if self.discovery.is_some() || self.demo {
            self.manual_section(ui, actions);
        }
    }

    fn sharing_card(&mut self, ui: &mut egui::Ui) {
        let mut sharing = self.config.sharing;
        let mut toggled = false;
        super::card(ui, |ui| {
            toggled = ui
                .checkbox(
                    &mut sharing,
                    egui::RichText::new("Share this computer and find other machines").strong(),
                )
                .on_hover_text(
                    "Announces this computer's role, name and readings on the local network",
                )
                .changed();
            if !sharing {
                ui.label(
                    egui::RichText::new(if super::full_info(ui) {
                        "Sharing is off. This computer is not announced and others are not looked for. Everything else in Stage Info works normally."
                    } else {
                        "Sharing is off."
                    })
                    .color(MUTED),
                );
                return;
            }
            if self.discovery.is_none() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Starting after the first reading…");
                });
            }
        });
        ui.add_space(8.0);
        if toggled {
            self.set_sharing(sharing);
        }
    }

    /// How finding machines works, after the list: one line, or every channel
    /// with its detail under Full info.
    fn channels_card(&self, ui: &mut egui::Ui) {
        let Some(discovery) = &self.discovery else {
            return;
        };
        if !self.config.sharing {
            return;
        }
        let health: Vec<(Channel, Health)> = discovery
            .state()
            .health
            .iter()
            .map(|(c, h)| (*c, h.clone()))
            .collect();
        ui.add_space(4.0);
        super::card(ui, |ui| {
            if !super::full_info(ui) {
                let (word, detail, color) = overall_health(&health);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Finding machines").size(13.0));
                    ui.label(egui::RichText::new(word).size(13.0).strong().color(color));
                    ui.label(egui::RichText::new(detail).size(12.0).color(MUTED));
                })
                .response
                .on_hover_text("Full info shows each way of finding machines");
                return;
            }
            egui::Grid::new("discovery-health")
                .num_columns(3)
                .spacing([14.0, 6.0])
                .show(ui, |ui| {
                    for (channel, health) in health {
                        let (word, color, detail) = match health {
                            Health::Starting => ("Starting", MUTED, String::new()),
                            Health::Working(d) => ("Working", GOOD, d),
                            Health::Degraded(d) => ("Limited", WARNING, d),
                            Health::Failed(d) => ("Not working", WARNING, d),
                        };
                        ui.label(egui::RichText::new(channel.label()).size(13.0));
                        ui.label(egui::RichText::new(word).size(13.0).strong().color(color));
                        ui.add(
                            egui::Label::new(egui::RichText::new(detail).size(12.0).color(MUTED))
                                .wrap(),
                        );
                        ui.end_row();
                    }
                });
            ui.label(
                egui::RichText::new(
                    "Machines stay visible through any channel that works; one failing channel does not affect the others or the rest of Stage Info.",
                )
                .size(12.0)
                .color(MUTED),
            );
        });
    }

    fn manual_section(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        ui.add_space(8.0);
        collection_heading(ui, "ADD A MACHINE BY IP ADDRESS", None);
        ui.label(
            egui::RichText::new(
                "For machines on another subnet or when automatic discovery is blocked. They are checked directly every few seconds.",
            )
            .size(12.0)
            .color(MUTED),
        );
        let mut add = false;
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.machines.manual_input)
                    .hint_text("192.168.1.20")
                    .desired_width(220.0),
            );
            add = (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                | ui.add_enabled(!self.demo, egui::Button::new("Add"))
                    .clicked();
        });
        if add && !self.demo {
            self.add_manual();
        }
        if let Some(error) = &self.machines.add_error {
            ui.label(egui::RichText::new(error).color(WARNING));
        }
        let Some(discovery) = &self.discovery else {
            return;
        };
        let manual: Vec<(String, Option<String>, Option<String>, bool)> = discovery
            .state()
            .manual
            .iter()
            .map(|m| {
                (
                    m.text.clone(),
                    m.peer_id.clone(),
                    m.last_error.clone(),
                    m.last_ok
                        .is_some_and(|at| at.elapsed() <= crate::discovery::ONLINE_WITHIN),
                )
            })
            .collect();
        for (text, _, error, ok) in manual {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&text).strong());
                if ok {
                    ui.label(egui::RichText::new("answering").color(GOOD));
                } else {
                    let reason = error.unwrap_or_else(|| "checking…".into());
                    ui.label(egui::RichText::new(reason).color(WARNING));
                }
                if ui.small_button("Remove").clicked() {
                    actions.remove_manual = Some(text.clone());
                }
            });
        }
    }

    fn add_manual(&mut self) {
        let Some(discovery) = &self.discovery else {
            return;
        };
        match discovery.add_manual(&self.machines.manual_input) {
            Ok(normalised) => {
                self.machines.add_error = None;
                self.machines.manual_input.clear();
                self.config.manual_peers.push(normalised);
                self.save_config();
            }
            Err(error) => self.machines.add_error = Some(error),
        }
    }

    pub(super) fn apply_machine_actions(&mut self, actions: &mut Actions) {
        if let Some(id) = actions.open_details.take() {
            if let Some(discovery) = &self.discovery {
                discovery.set_viewing(Some(&id));
            }
            self.machines.details_open = Some(id);
        }
        if let Some(id) = actions.forget.take() {
            if let Some(discovery) = &self.discovery {
                discovery.forget(&id);
            }
            if self.machines.details_open.as_deref() == Some(id.as_str()) {
                self.machines.details_open = None;
            }
        }
        if let Some(text) = actions.remove_manual.take() {
            if let Some(discovery) = &self.discovery {
                discovery.remove_manual(&text);
            }
            self.config.manual_peers.retain(|m| *m != text);
            self.save_config();
        }
    }

    fn peer_details(&self, id: &str) -> Option<(Row, Option<Snapshot>, Option<Duration>)> {
        let row = self.rows().into_iter().find(|r| r.id == id)?;
        if self.demo {
            return Some((row, Some(model::demo()), Some(Duration::from_secs(1))));
        }
        let discovery = self.discovery.as_ref()?;
        let state = discovery.state();
        let peer = state.peers.get(id)?;
        Some((
            row,
            peer.details.clone(),
            peer.details_at.map(|at| at.elapsed()),
        ))
    }

    /// Everything another machine shares, in a window over the main view.
    /// Its Full info / Less info button is the header's, repeated.
    pub(super) fn details_window(&mut self, ctx: &egui::Context, actions: &mut Actions) {
        let Some(id) = self.machines.details_open.clone() else {
            return;
        };
        let data = self.peer_details(&id);
        let title = data.as_ref().map_or_else(
            || "Machine".to_string(),
            |(row, _, _)| row.title().to_string(),
        );
        let mut open = true;
        egui::Window::new(egui::RichText::new(title).strong())
            .id(egui::Id::new(("peer-details", &id)))
            .open(&mut open)
            .default_size([720.0, 600.0])
            .vscroll(true)
            .show(ctx, |ui| {
                let Some((row, snapshot, age)) = data else {
                    ui.label("This machine is no longer listed.");
                    return;
                };
                // Room on the right so the floating scroll bar never covers the cards.
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        right: 12,
                        ..Default::default()
                    })
                    .show(ui, |ui| {
                        details_body(
                            ui,
                            &row,
                            snapshot.as_ref(),
                            age,
                            &mut self.full_info,
                            &mut self.machines.show_disconnected,
                            actions,
                        );
                    });
            });
        if !open {
            self.machines.details_open = None;
            if let Some(discovery) = &self.discovery {
                discovery.set_viewing(None);
            }
        }
    }
}

fn peer_menu(response: &egui::Response, row: &Row, actions: &mut Actions) {
    response.context_menu(|ui| {
        if ui.button("Show all information").clicked() {
            actions.open_details = Some(row.id.clone());
            ui.close_menu();
        }
        if let Some(ip) = row.first_ip()
            && ui.button(format!("Copy IP {ip}")).clicked()
        {
            actions.copy = Some(CopyRequest {
                value: ip,
                description: format!("{} IP address", row.title()),
            });
            ui.close_menu();
        }
        if row.can_change_ip && ui.button("Change IP address…").clicked() {
            actions.change_ip = Some(row.id.clone());
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Forget until seen again").clicked() {
            actions.forget = Some(row.id.clone());
            ui.close_menu();
        }
    });
}

fn peer_card(ui: &mut egui::Ui, row: &Row, actions: &mut Actions) {
    let color = status_color(row.status);
    let dim = matches!(row.status, PeerStatus::Offline);
    // The card senses clicks below its own buttons (registered first), so the
    // Details/launch/IP buttons and selectable text still receive theirs.
    let card = ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
        egui::Frame::new()
        .fill(if dim { PANEL.gamma_multiply(0.6) } else { PANEL })
        .stroke(egui::Stroke::new(
            if row.status == PeerStatus::Online { 1.5_f32 } else { 1.0_f32 },
            if row.status == PeerStatus::Online { color.gamma_multiply(0.7) } else { BORDER },
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let full = super::full_info(ui);
            ui.horizontal_wrapped(|ui| {
                if row.identity.role.is_empty() {
                    ui.label(egui::RichText::new("No role set").size(17.0).italics().color(MUTED));
                } else {
                    ui.label(
                        egui::RichText::new(&row.identity.role)
                            .size(20.0)
                            .strong()
                            .color(if dim { MUTED } else { egui::Color32::WHITE }),
                    );
                }
                pill(ui, color, row.status.label());
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("COMPUTER").size(10.0).strong().color(MUTED));
                ui.label(egui::RichText::new(&row.identity.name).strong());
                if full {
                    ui.label(
                        egui::RichText::new(format!(
                            "Stage Info {} · {}",
                            row.identity.version, row.identity.os
                        ))
                        .size(12.0)
                        .color(MUTED),
                    );
                }
            });
            let ips: Vec<String> = row
                .identity
                .addresses
                .iter()
                .take(3)
                .map(ToString::to_string)
                .collect();
            match &row.summary {
                Some(summary) if !summary.networks.is_empty() => {
                    for line in &summary.networks {
                        ui.add(
                            egui::Label::new(egui::RichText::new(line).size(14.0).strong())
                                .selectable(true),
                        );
                    }
                }
                _ if !ips.is_empty() => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(ips.join("   ")).size(17.0).strong(),
                        )
                        .selectable(true),
                    );
                }
                _ => {}
            }
            if let Some(summary) = &row.summary {
                for (line, differs) in &summary.displays {
                    let text = egui::RichText::new(line).size(13.0);
                    ui.add(
                        egui::Label::new(if *differs { text.color(WARNING) } else { text })
                            .selectable(true),
                    )
                    .on_hover_text(if *differs {
                        "Desktop and output signal sizes differ: the graphics driver scales the picture"
                    } else {
                        "Output size and refresh rate"
                    });
                }
                if !summary.apps.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (index, (text, unhealthy)) in summary.apps.iter().enumerate() {
                            if index > 0 {
                                ui.label(egui::RichText::new("·").size(13.0).color(MUTED));
                            }
                            let chip = egui::RichText::new(text).size(13.0);
                            ui.label(if *unhealthy { chip.color(WARNING) } else { chip.color(ACCENT) })
                                .on_hover_text("Show application running there");
                        }
                    });
                }
                for note in &summary.notes {
                    ui.label(egui::RichText::new(note).size(12.0).color(WARNING));
                }
                if dim {
                    ui.label(
                        egui::RichText::new("Last values received; not current.")
                            .size(12.0)
                            .color(MUTED),
                    );
                }
            }
            let seen = match row.status {
                PeerStatus::Online | PeerStatus::ListedOnly if !full => None,
                PeerStatus::Online | PeerStatus::ListedOnly => {
                    let via: Vec<&str> = row.channels.iter().map(|c| c.label()).collect();
                    Some(format!("Seen via {}", via.join(" · ")))
                }
                _ => Some(format!(
                    "Last seen {}",
                    row.last_seen.map_or_else(|| "never".into(), ago)
                )),
            };
            if let Some(seen) = seen {
                ui.label(egui::RichText::new(seen).size(12.0).color(if dim { WARNING } else { MUTED }));
            }
            if row.status == PeerStatus::ListedOnly {
                ui.label(
                    egui::RichText::new(
                        "Announced by mDNS, but direct checks do not get through: a firewall may block Stage Info on that machine.",
                    )
                    .size(12.0)
                    .color(WARNING),
                );
            } else if row.status != PeerStatus::Online
                && let Some(error) = &row.details_error
            {
                ui.label(egui::RichText::new(error).size(12.0).color(MUTED));
            } else if row.summary.is_none() {
                ui.label(
                    egui::RichText::new("Full details not received yet (checked directly every few seconds).")
                        .size(12.0)
                        .color(MUTED),
                );
            }
            if row.dropped > 0 {
                ui.label(egui::RichText::new(NOT_UNDERSTOOD).size(12.0).color(MUTED));
            }
            ui.horizontal(|ui| {
                let details = ui.button("Details").clicked();
                for (app, name, relaunch) in row.remote_apps() {
                    let label = if relaunch {
                        format!("Restart {name}…")
                    } else {
                        format!("Start {name}…")
                    };
                    if ui
                        .button(label)
                        .on_hover_text("Asks that computer; someone there must accept")
                        .clicked()
                    {
                        actions.remote_launch = Some(super::RemoteLaunch {
                            machine: row.id.clone(),
                            app,
                            name,
                            relaunch,
                        });
                    }
                }
                if row.can_change_ip
                    && ui
                        .button("Change IP address…")
                        .on_hover_text("Asks that computer; someone there must accept")
                        .clicked()
                {
                    actions.change_ip = Some(row.id.clone());
                }
                details
            })
            .inner
        })
        .inner
    });
    let response = card
        .response
        .on_hover_text("Click for everything this machine shares");
    if card.inner || response.clicked() {
        actions.open_details = Some(row.id.clone());
    }
    peer_menu(&response, row, actions);
    ui.add_space(8.0);
}

/// A machine's details: a header card (role, status, computer, addresses,
/// Full info and copy buttons), then networks, displays and applications;
/// with `full`, also its version, channels, timings, every network and
/// display detail and the computer section. `full` is the window-wide choice.
fn details_body(
    ui: &mut egui::Ui,
    row: &Row,
    snapshot: Option<&Snapshot>,
    age: Option<Duration>,
    full: &mut bool,
    show_disconnected: &mut bool,
    actions: &mut Actions,
) {
    details_header(ui, row, snapshot, age, full, actions);
    let full = *full;
    if row.status != PeerStatus::Online && snapshot.is_some() {
        banner(
            ui,
            WARNING,
            "NOT CURRENT",
            "These are the last values received; the machine is not answering now.",
        );
    }
    if row.dropped > 0 {
        ui.label(
            egui::RichText::new(format!("{NOT_UNDERSTOOD} ({} values ignored)", row.dropped))
                .size(12.0)
                .color(MUTED),
        );
        ui.add_space(4.0);
    }
    let Some(snapshot) = snapshot else {
        let message = row
            .details_error
            .clone()
            .unwrap_or_else(|| "Waiting for this machine to answer a direct check…".into());
        banner(ui, WARNING, "NO DETAILS YET", &message);
        return;
    };

    ui.add_space(6.0);
    match &snapshot.networks {
        Ok(networks) if networks.is_empty() => {
            collection_heading(ui, "NETWORK", Some(0));
            empty_card(ui, "No network adapters there", "Nothing to show.");
        }
        Ok(networks) => network_list(ui, networks, full, show_disconnected, actions),
        Err(error) => {
            collection_heading(ui, "NETWORK", None);
            unavailable_there(ui, "Network information unavailable", error);
        }
    }

    ui.add_space(10.0);
    match &snapshot.displays {
        Ok(displays) => {
            collection_heading(ui, "DISPLAYS", Some(displays.len()));
            if displays.is_empty() {
                empty_card(ui, "No active displays there", "Nothing to show.");
            }
            for display in displays {
                display_card(ui, displays, display, full, None, actions);
                ui.add_space(6.0);
            }
        }
        Err(error) => {
            collection_heading(ui, "DISPLAYS", None);
            unavailable_there(ui, "Display information unavailable", error);
        }
    }

    ui.add_space(10.0);
    match &snapshot.applications {
        Ok(apps) => {
            collection_heading(ui, "SHOW APPLICATIONS", Some(apps.len()));
            if apps.is_empty() {
                empty_card(ui, "No show applications running", "Nothing to show.");
            } else {
                card(ui, |ui| super::apps::app_rows(ui, apps));
                ui.add_space(6.0);
            }
        }
        Err(error) => {
            collection_heading(ui, "SHOW APPLICATIONS", None);
            unavailable_there(ui, "Applications unavailable", error);
        }
    }

    if full {
        ui.add_space(10.0);
        collection_heading(ui, "COMPUTER DETAILS", None);
        card(ui, |ui| {
            detail_grid(
                ui,
                &format!("peer-system-{}", row.id),
                &super::system_rows(snapshot.system.as_ref()),
            );
        });
    }
}

/// The top card: who the machine is, how to reach it, and the window's buttons.
fn details_header(
    ui: &mut egui::Ui,
    row: &Row,
    snapshot: Option<&Snapshot>,
    age: Option<Duration>,
    full: &mut bool,
    actions: &mut Actions,
) {
    let color = status_color(row.status);
    let online = row.status == PeerStatus::Online;
    egui::Frame::new()
        .fill(PANEL)
        .stroke(egui::Stroke::new(
            if online { 1.5_f32 } else { 1.0_f32 },
            if online {
                color.gamma_multiply(0.7)
            } else {
                BORDER
            },
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("MACHINE ROLE")
                        .size(11.0)
                        .strong()
                        .color(ACCENT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if *full { "Less info" } else { "Full info" };
                    if ui
                        .add_sized([84.0, 28.0], egui::Button::new(label).selected(*full))
                        .on_hover_text(if *full {
                            "Show only the essentials (everywhere, like the header button)"
                        } else {
                            "Show every detail (everywhere, like the header button)"
                        })
                        .clicked()
                    {
                        *full = !*full;
                    }
                    if let Some(snapshot) = snapshot
                        && ui
                            .add_sized([112.0, 28.0], egui::Button::new("Copy summary"))
                            .on_hover_text("Copy this machine's information as plain text")
                            .clicked()
                    {
                        actions.copy = Some(CopyRequest {
                            value: report::text(snapshot, &row.identity.role, false),
                            description: format!("{} summary", row.title()),
                        });
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if row.identity.role.is_empty() {
                    ui.label(
                        egui::RichText::new("No role set")
                            .size(20.0)
                            .italics()
                            .color(MUTED),
                    );
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&row.identity.role).size(24.0).strong(),
                        )
                        .selectable(true),
                    );
                }
                pill(ui, color, row.status.label());
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("COMPUTER")
                        .size(10.0)
                        .strong()
                        .color(MUTED),
                );
                ui.add(
                    egui::Label::new(egui::RichText::new(&row.identity.name).strong())
                        .selectable(true),
                );
                if *full {
                    ui.label(
                        egui::RichText::new(format!(
                            "Stage Info {} · {}",
                            row.identity.version, row.identity.os
                        ))
                        .size(12.0)
                        .color(MUTED),
                    );
                }
            });
            let addresses: Vec<String> = row
                .identity
                .addresses
                .iter()
                .map(ToString::to_string)
                .collect();
            if !addresses.is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(addresses.join("   "))
                            .size(18.0)
                            .strong(),
                    )
                    .selectable(true),
                );
            }
            if *full {
                ui.add_space(4.0);
                ui.separator();
                let via: Vec<&str> = row.channels.iter().map(|c| c.label()).collect();
                detail_grid(
                    ui,
                    &format!("peer-ident-{}", row.id),
                    &[
                        (
                            "Reached via",
                            if via.is_empty() {
                                "nothing recently".into()
                            } else {
                                via.join(", ")
                            },
                        ),
                        (
                            "Last seen",
                            row.last_seen.map_or_else(|| "never".into(), ago),
                        ),
                        ("Details read", age.map_or_else(|| "not yet".into(), ago)),
                    ],
                );
            }
        });
    ui.add_space(8.0);
}

/// A section that machine could not read; other sections are unaffected.
fn unavailable_there(ui: &mut egui::Ui, title: &str, reason: &str) {
    card(ui, |ui| {
        ui.label(
            egui::RichText::new(title)
                .size(15.0)
                .strong()
                .color(WARNING),
        );
        ui.add(egui::Label::new(egui::RichText::new(reason).color(MUTED)).selectable(true));
    });
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_short_until_full_info() {
        let row = &demo_rows()[0];
        let snapshot = model::demo();
        let shown = |full: bool| {
            let ctx = egui::Context::default();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let mut actions = Actions::default();
                    let mut disconnected = false;
                    let mut full = full;
                    details_body(
                        ui,
                        row,
                        Some(&snapshot),
                        None,
                        &mut full,
                        &mut disconnected,
                        &mut actions,
                    );
                });
            });
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(text) => out.push(text.galley.text().to_string()),
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            let mut out = Vec::new();
            output.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
            out
        };
        let short = shown(false);
        let full = shown(true);
        for text in ["COMPUTER", "CONNECTED ADAPTERS", "DISPLAYS", "Full info"] {
            assert!(short.iter().any(|t| t == text), "{text}");
        }
        // The window repeats the header's toggle, labelled the same way.
        assert!(full.iter().any(|t| t == "Less info"));
        for text in ["COMPUTER DETAILS", "Reached via", "Last seen"] {
            assert!(!short.iter().any(|t| t == text), "{text}");
            assert!(full.iter().any(|t| t == text), "{text}");
        }
    }

    #[test]
    fn channel_health_is_summarized_in_one_word() {
        use Health::*;
        let of = |list: Vec<Health>| {
            let health: Vec<(Channel, Health)> = list
                .into_iter()
                .enumerate()
                .map(|(i, h)| (Channel::ALL[i], h))
                .collect();
            overall_health(&health).0
        };
        assert_eq!(of(vec![]), "Starting");
        assert_eq!(of(vec![Starting, Starting]), "Starting");
        assert_eq!(
            of(vec![Working("a".into()), Working("b".into())]),
            "Working"
        );
        assert_eq!(of(vec![Working("a".into()), Failed("b".into())]), "Limited");
        assert_eq!(of(vec![Working("a".into()), Starting]), "Working");
        assert_eq!(
            of(vec![Degraded("a".into()), Failed("b".into())]),
            "Limited"
        );
        assert_eq!(of(vec![Failed("a".into()), Starting]), "Starting");
        assert_eq!(
            of(vec![Failed("a".into()), Failed("b".into())]),
            "Not working"
        );
    }

    #[test]
    fn demo_rows_cover_every_status_and_titles_fall_back_to_the_name() {
        let rows = demo_rows();
        for status in [
            PeerStatus::Online,
            PeerStatus::NotResponding,
            PeerStatus::Offline,
        ] {
            assert!(rows.iter().any(|r| r.status == status));
        }
        let unnamed = rows.iter().find(|r| r.identity.role.is_empty()).unwrap();
        assert_eq!(unnamed.title(), "EXAMPLE-SPARE");
        assert_eq!(rows[0].title(), "PowerPoint Main");
        assert_eq!(rows[0].first_ip().as_deref(), Some("192.0.2.11"));
        assert!(rows.iter().all(|r| r.summary.is_some()));
    }

    #[test]
    fn summaries_show_addresses_with_prefix_and_flag_scaled_outputs() {
        let summary = summarize(&model::demo());
        assert!(summary.networks[0].ends_with(": 192.0.2.10/24, 198.51.100.42/24"));
        // Disconnected adapters are left out of the card.
        assert!(
            summary
                .networks
                .iter()
                .all(|line| !line.contains("unplugged"))
        );
        let (first, differs) = &summary.displays[0];
        assert!(differs);
        assert!(first.contains("desktop 1920 × 1080, signal 3840 × 2160 · 59.94 Hz"));
        assert!(!summary.displays[1].1);
        assert!(summary.notes.is_empty());

        let mut broken = model::demo();
        broken.displays = Err("no display API".into());
        broken.networks = Ok(vec![]);
        let summary = summarize(&broken);
        assert!(summary.networks.is_empty());
        assert_eq!(summary.notes, ["Displays unavailable: no display API"]);
        broken.displays = Ok(vec![]);
        assert_eq!(summarize(&broken).displays[0].0, "No active displays");
    }

    /// Renders one card and returns the actions it produced plus its rect.
    fn card_frame(
        ctx: &egui::Context,
        row: &Row,
        events: Vec<egui::Event>,
    ) -> (Actions, egui::Rect) {
        let mut actions = Actions::default();
        let mut rect = egui::Rect::NOTHING;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(780.0, 640.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                peer_card(ui, row, &mut actions);
                rect = ui.min_rect();
            });
        });
        (actions, rect)
    }

    fn click(ctx: &egui::Context, row: &Row, at: egui::Pos2) -> Actions {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = card_frame(ctx, row, vec![egui::Event::PointerMoved(at), button(true)]);
        card_frame(ctx, row, vec![button(false)]).0
    }

    #[test]
    fn card_details_button_and_card_click_open_details() {
        let row = &demo_rows()[0];
        let ctx = egui::Context::default();
        let (_, card) = card_frame(&ctx, row, vec![]);
        // Buttons sense clicks only; the bottom-left one is "Details".
        let details = ctx.viewport(|viewport| {
            viewport
                .prev_pass
                .widgets
                .layers()
                .flat_map(|(_, widgets)| widgets.iter())
                .filter(|w| w.sense == egui::Sense::click() && w.rect != card)
                .filter(|w| card.contains_rect(w.rect))
                .map(|w| w.rect)
                .max_by(|a, b| {
                    a.top()
                        .total_cmp(&b.top())
                        .then(b.left().total_cmp(&a.left()))
                })
                .expect("the card shows a Details button")
        });
        let actions = click(&ctx, row, details.center());
        assert_eq!(actions.open_details.as_deref(), Some(row.id.as_str()));
        // The card's own padding opens the details too.
        let actions = click(&ctx, row, card.right_top() + egui::vec2(-4.0, 4.0));
        assert_eq!(actions.open_details.as_deref(), Some(row.id.as_str()));
    }
}
