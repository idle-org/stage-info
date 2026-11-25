//! Selectable values and explicit copy controls; no native queries in rendering.
use crate::{
    config::{Config, Tab},
    model::{self, Address, Display, Pixels, Snapshot},
    platform,
};
use eframe::egui;
use std::time::{Duration, Instant};

const ACCENT: egui::Color32 = egui::Color32::from_rgb(77, 171, 247);
const GOOD: egui::Color32 = egui::Color32::from_rgb(96, 210, 156);
const WARNING: egui::Color32 = egui::Color32::from_rgb(255, 193, 92);
const MUTED: egui::Color32 = egui::Color32::from_rgb(156, 166, 180);
const PANEL: egui::Color32 = egui::Color32::from_rgb(27, 32, 40);
const RAISED: egui::Color32 = egui::Color32::from_rgb(34, 40, 50);
const BORDER: egui::Color32 = egui::Color32::from_rgb(57, 66, 80);

struct CopyRequest {
    value: String,
    description: String,
}
struct CopyNotice {
    description: String,
    at: Instant,
}

pub struct App {
    tab: Tab,
    demo: bool,
    snapshot: Snapshot,
    error: Option<String>,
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
            error: None,
            config_error,
            copied: None,
        };
        app.refresh();
        app
    }

    fn refresh(&mut self) {
        let result = if self.demo {
            Ok(model::demo())
        } else {
            platform::collect()
        };
        self.snapshot = Snapshot::default();
        self.error = None;
        match result {
            Ok(snapshot) => self.snapshot = snapshot,
            Err(error) => self.error = Some(error),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        configure_theme(ctx);
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::F5)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::R)
        }) {
            self.refresh();
        }

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(24, 18))
                    .stroke(egui::Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| self.header(ui));
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(20, 24, 30))
                    .inner_margin(egui::Margin::symmetric(24, 10)),
            )
            .show(ctx, |ui| navigation(ui, &mut self.tab));

        let mut request = None;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(20, 24, 30))
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                self.notices(ui);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.tab {
                            Tab::Overview => overview(ui, &self.snapshot, &mut request),
                            Tab::Network => network_details(ui, &self.snapshot, &mut request),
                            Tab::Displays => display_details(ui, &self.snapshot, &mut request),
                        }
                    });
            });
        if let Some(CopyRequest { value, description }) = request {
            ctx.copy_text(value);
            self.copied = Some(CopyNotice {
                description,
                at: Instant::now(),
            });
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() < 640.0 {
            self.header_title(ui);
            ui.add_space(8.0);
            ui.horizontal(|ui| self.header_actions(ui));
        } else {
            ui.horizontal(|ui| {
                ui.vertical(|ui| self.header_title(ui));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.header_actions(ui);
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
        ui.label(
            egui::RichText::new("This computer, at a glance")
                .size(25.0)
                .strong(),
        );
        ui.label(
            egui::RichText::new("Network addresses and display signals for show setup")
                .size(13.0)
                .color(MUTED),
        );
    }

    fn header_actions(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_sized(
                [118.0, 38.0],
                egui::Button::new(egui::RichText::new("Refresh now").strong())
                    .fill(ACCENT)
                    .stroke(egui::Stroke::NONE),
            )
            .on_hover_text("Read everything again (F5 or Ctrl+R)")
            .clicked()
        {
            self.refresh();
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
        if let Some(e) = &self.error {
            banner(ui, WARNING, "LIVE INFORMATION UNAVAILABLE", e);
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

fn configure_theme(ctx: &egui::Context) {
    ctx.style_mut(|s| {
        s.visuals = egui::Visuals::dark();
        s.visuals.panel_fill = egui::Color32::from_rgb(20, 24, 30);
        s.visuals.faint_bg_color = RAISED;
        s.visuals.widgets.inactive.bg_fill = RAISED;
        s.visuals.widgets.inactive.weak_bg_fill = RAISED;
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
        s.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(46, 55, 68);
        s.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
        s.visuals.widgets.active.bg_fill = ACCENT;
        s.visuals.selection.bg_fill = egui::Color32::from_rgb(38, 96, 138);
        s.spacing.item_spacing = egui::vec2(10.0, 10.0);
        s.spacing.button_padding = egui::vec2(14.0, 8.0);
        s.interaction.selectable_labels = true;
    });
}

fn navigation(ui: &mut egui::Ui, current: &mut Tab) {
    ui.horizontal(|ui| {
        for (tab, label) in [
            (Tab::Overview, "Overview"),
            (Tab::Network, "Network"),
            (Tab::Displays, "Displays"),
        ] {
            let selected = *current == tab;
            let button =
                egui::Button::new(egui::RichText::new(label).strong().color(if selected {
                    egui::Color32::WHITE
                } else {
                    MUTED
                }))
                .selected(selected)
                .fill(if selected {
                    egui::Color32::from_rgb(38, 96, 138)
                } else {
                    egui::Color32::TRANSPARENT
                })
                .stroke(if selected {
                    egui::Stroke::new(1.0_f32, ACCENT)
                } else {
                    egui::Stroke::NONE
                });
            if ui.add_sized([104.0, 34.0], button).clicked() {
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

fn overview(ui: &mut egui::Ui, s: &Snapshot, copy: &mut Option<CopyRequest>) {
    network_cards(ui, s, copy);
    ui.add_space(18.0);
    display_cards(ui, s, copy);
}
fn network_details(ui: &mut egui::Ui, s: &Snapshot, copy: &mut Option<CopyRequest>) {
    section_heading(
        ui,
        "NETWORK",
        "Addresses by connection",
        "Each address stays attached to its adapter so show networks are easy to distinguish.",
    );
    network_cards(ui, s, copy);
    ui.add_space(12.0);
    coming_soon(
        ui,
        "More connection details",
        "Link state and speed, DHCP or manual configuration, gateway, MAC address and IPv6 are planned.",
    );
}
fn display_details(ui: &mut egui::Ui, s: &Snapshot, copy: &mut Option<CopyRequest>) {
    section_heading(
        ui,
        "DISPLAYS",
        "Desktop and output signal",
        "These values stay separate so Windows scaling and output conversion remain visible.",
    );
    display_cards(ui, s, copy);
    ui.add_space(12.0);
    coming_soon(
        ui,
        "More signal details",
        "Refresh rate, connector, primary screen, duplicate or extend mode, scaling and HDR are planned.",
    );
}

fn network_cards(ui: &mut egui::Ui, s: &Snapshot, copy: &mut Option<CopyRequest>) {
    if s.networks.is_empty() {
        empty_card(
            ui,
            "No network addresses to show",
            "Refresh after connecting a network cable or Wi-Fi.",
        );
        return;
    }
    for network in &s.networks {
        card(ui, |ui| {
            ui.label(egui::RichText::new(&network.name).size(16.0).strong());
            ui.label(
                egui::RichText::new("NETWORK ADAPTER")
                    .size(10.0)
                    .color(MUTED),
            );
            ui.add_space(6.0);
            for (i, address) in network.addresses.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                address_row(ui, address, copy);
            }
        });
        ui.add_space(10.0);
    }
}

fn address_row(ui: &mut egui::Ui, a: &Address, copy: &mut Option<CopyRequest>) {
    let ip = a.ip.to_string();
    let mask = a.mask_label();
    if ui.available_width() >= 520.0 {
        ui.horizontal(|ui| {
            ui.vertical(|ui| address_value(ui, &ip, &mask));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                address_actions(ui, &ip, &mask, copy);
            });
        });
    } else {
        address_value(ui, &ip, &mask);
        ui.horizontal(|ui| address_actions(ui, &ip, &mask, copy));
    }
}

fn address_value(ui: &mut egui::Ui, ip: &str, mask: &str) {
    ui.label(
        egui::RichText::new("IP ADDRESS")
            .size(10.0)
            .strong()
            .color(MUTED),
    );
    ui.add(egui::Label::new(egui::RichText::new(ip).size(30.0).strong()).selectable(true));
    ui.label(
        egui::RichText::new(format!("Netmask  {mask}"))
            .size(13.0)
            .color(MUTED),
    );
}

fn address_actions(ui: &mut egui::Ui, ip: &str, mask: &str, copy: &mut Option<CopyRequest>) {
    if primary_copy(ui, "Copy IP").clicked() {
        *copy = Some(CopyRequest {
            value: ip.into(),
            description: "IP address".into(),
        });
    }
    if ui
        .add_sized([92.0, 36.0], egui::Button::new("Copy mask"))
        .clicked()
    {
        *copy = Some(CopyRequest {
            value: mask.into(),
            description: "Netmask".into(),
        });
    }
}

fn display_cards(ui: &mut egui::Ui, s: &Snapshot, copy: &mut Option<CopyRequest>) {
    if s.displays.is_empty() {
        empty_card(
            ui,
            "No display information to show",
            "Refresh after connecting or waking a display.",
        );
        return;
    }
    for display in &s.displays {
        display_card(ui, display, copy);
        ui.add_space(10.0);
    }
}

fn display_card(ui: &mut egui::Ui, d: &Display, copy: &mut Option<CopyRequest>) {
    card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(&d.name).size(16.0).strong());
            if d.differs() {
                pill(ui, WARNING, "SIGNAL DIFFERS");
            } else if d.desktop.is_some() && d.signal.is_some() {
                pill(ui, GOOD, "MATCHING");
            }
        });
        ui.add_space(8.0);
        if ui.available_width() >= 600.0 {
            ui.columns(2, |cols| {
                resolution(&mut cols[0], "DESKTOP", d.desktop, copy);
                resolution(&mut cols[1], "ACTIVE SIGNAL", d.signal, copy);
            });
        } else {
            resolution(ui, "DESKTOP", d.desktop, copy);
            ui.add_space(8.0);
            resolution(ui, "ACTIVE SIGNAL", d.signal, copy);
        }
        if d.differs() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("The desktop canvas and the signal leaving the computer use different pixel sizes.").color(WARNING));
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
    copy: &mut Option<CopyRequest>,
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
                let value = pixels.to_string();
                ui.add(
                    egui::Label::new(egui::RichText::new(&value).size(27.0).strong())
                        .selectable(true),
                );
                if ui.button("Copy resolution").clicked() {
                    *copy = Some(CopyRequest {
                        value,
                        description: format!("{label} resolution"),
                    });
                }
            } else {
                ui.label(egui::RichText::new("Unavailable").size(23.0).color(MUTED));
                ui.add_enabled(false, egui::Button::new("Copy resolution"));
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
}
fn coming_soon(ui: &mut egui::Ui, title: &str, message: &str) {
    egui::Frame::new()
        .fill(RAISED.gamma_multiply(0.45))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(title).strong().color(MUTED));
            ui.label(egui::RichText::new(message).size(12.0).color(MUTED));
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
            .fill(egui::Color32::from_rgb(38, 96, 138))
            .stroke(egui::Stroke::new(1.0_f32, ACCENT)),
    )
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.show(ctx);
    }
}
