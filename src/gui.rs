//! Selectable values and explicit copy controls; no native queries in rendering.
use crate::{
    config::{Config, Tab},
    model::{self, Snapshot},
    platform,
};
use eframe::egui;

pub struct App {
    tab: Tab,
    demo: bool,
    snapshot: Snapshot,
    error: Option<String>,
    config_error: Option<String>,
    copied: Option<std::time::Instant>,
}

impl App {
    pub fn new(config: Result<Config, String>, demo: bool) -> Self {
        let (tab, config_error) = match config {
            Ok(config) => (config.start_tab, None),
            Err(error) => (Tab::Overview, Some(error)),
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
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Stage Info");
            ui.label("Network and screens, at a glance");
            if let Some(error) = &self.config_error {
                ui.colored_label(egui::Color32::YELLOW, format!("Preferences not loaded: {error}. Using defaults; file unchanged."));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Refresh").clicked() { self.refresh(); }
                if ui.checkbox(&mut self.demo, "Preview demo").changed() { self.refresh(); }
                if self.copied.is_some_and(|time| time.elapsed().as_secs() < 2) {
                    ui.label("Copied");
                    ctx.request_repaint_after(std::time::Duration::from_secs(2));
                }
            });
            if self.demo {
                ui.colored_label(egui::Color32::YELLOW, "DEMO — example values, not this computer");
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Overview, "At a glance");
                ui.selectable_value(&mut self.tab, Tab::Network, "Network details");
                ui.selectable_value(&mut self.tab, Tab::Displays, "Display details");
            });
            ui.separator();
            if let Some(error) = &self.error { ui.label(error); }
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.tab != Tab::Displays {
                    ui.heading("IP addresses");
                    if self.snapshot.networks.is_empty() { ui.label("Network information unavailable"); }
                    for network in &self.snapshot.networks {
                        ui.group(|ui| {
                            ui.label(&network.name);
                            for address in &network.addresses {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(egui::Label::new(egui::RichText::new(address.ip.to_string()).size(28.0)).selectable(true));
                                    ui.add(egui::Label::new(egui::RichText::new(address.mask_label()).small()).selectable(true));
                                    if ui.button("Copy IP").clicked() {
                                        ctx.copy_text(address.ip.to_string());
                                        self.copied = Some(std::time::Instant::now());
                                    }
                                    if ui.button("Copy mask").clicked() {
                                        ctx.copy_text(address.mask_label());
                                        self.copied = Some(std::time::Instant::now());
                                    }
                                });
                            }
                        });
                    }
                    if self.tab == Tab::Network {
                        ui.label("Planned: link state and speed, DHCP/manual, gateway, MAC address and IPv6.");
                    }
                    ui.add_space(16.0);
                }
                if self.tab != Tab::Network {
                    ui.heading("Displays");
                    if self.snapshot.displays.is_empty() { ui.label("Display information unavailable"); }
                    for display in &self.snapshot.displays {
                        ui.group(|ui| {
                            ui.label(&display.name);
                            for (label, value) in [("Desktop", display.desktop), ("Active signal", display.signal)] {
                                let value = value.map_or_else(|| "Unavailable".into(), |v| v.to_string());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(label);
                                    ui.add(egui::Label::new(egui::RichText::new(&value).size(24.0)).selectable(true));
                                    if value != "Unavailable" && ui.button(format!("Copy {label}")).clicked() {
                                        ctx.copy_text(value);
                                        self.copied = Some(std::time::Instant::now());
                                    }
                                });
                            }
                            if display.differs() {
                                ui.colored_label(egui::Color32::YELLOW, "Desktop and output signal differ");
                            }
                            ui.label("Active signal is the output reported by the computer. A downstream scaler may change it.");
                        });
                    }
                    if self.tab == Tab::Displays {
                        ui.label("Planned: refresh rate, connector, primary screen, duplicate/extend, scaling and HDR.");
                    }
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.show(ctx);
    }
}
