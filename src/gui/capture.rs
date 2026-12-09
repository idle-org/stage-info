//! Debug-only screenshots of labelled demo data for the manual and help
//! (`--demo-data --capture DIR`). Each scene sets up the window, waits a few
//! frames for layout to settle, then saves a binary PPM (no image dependency;
//! convert with any image tool). Never available with live data.
use super::App;
use crate::config::Tab;
use eframe::egui;
use std::{io::Write as _, path::PathBuf};

/// Every scene, in order: file name and what the window shows.
pub const SCENES: [&str; 11] = [
    "01-overview",
    "02-role-not-set",
    "03-role-edit",
    "04-network",
    "05-network-disconnected",
    "06-displays",
    "07-machines",
    "08-machine-details",
    "09-show-applications",
    "10-computer",
    "11-manage-applications",
];

/// Frames to draw before each screenshot, so layout and fonts settle.
const SETTLE_FRAMES: u32 = 8;

pub struct Capture {
    dir: PathBuf,
    scene: usize,
    frames: u32,
    requested: bool,
}

impl Capture {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            scene: 0,
            frames: 0,
            requested: false,
        }
    }
}

impl App {
    /// Put the window in the state shown by scene `index`.
    pub(super) fn apply_scene(&mut self, index: usize) {
        self.role_edit = None;
        self.machines.details_open = None;
        self.show_disconnected = false;
        self.apps.reveal = false;
        self.apps.manage_open = false;
        self.config.role = "PowerPoint Main".into();
        self.tab = Tab::Overview;
        match SCENES[index] {
            "02-role-not-set" => self.config.role.clear(),
            "03-role-edit" => {
                self.role_edit = Some("PC Video 1".into());
                self.config.recent_roles = vec!["PC Video 1".into(), "PC Vdeo 1".into()];
            }
            "04-network" => self.tab = Tab::Network,
            "05-network-disconnected" => {
                self.tab = Tab::Network;
                self.show_disconnected = true;
            }
            "06-displays" => self.tab = Tab::Displays,
            "07-machines" => self.tab = Tab::Machines,
            "08-machine-details" => {
                self.tab = Tab::Machines;
                self.machines.details_open = Some("demo1".into());
            }
            "09-show-applications" => self.apps.reveal = true,
            "10-computer" => self.tab = Tab::Computer,
            "11-manage-applications" => {
                self.apps.reveal = true;
                self.open_manage();
            }
            _ => {}
        }
    }

    /// Drive the capture: call once per frame. Returns `true` when finished.
    pub(super) fn capture_frame(&mut self, ctx: &egui::Context) -> bool {
        let Some(capture) = self.capture.as_mut() else {
            return false;
        };
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot {
            let path = capture.dir.join(format!("{}.ppm", SCENES[capture.scene]));
            match write_ppm(&path, &image) {
                Ok(()) => println!("Saved {}", path.display()),
                Err(error) => eprintln!("Cannot save {}: {error}", path.display()),
            }
            capture.scene += 1;
            capture.frames = 0;
            capture.requested = false;
            if capture.scene == SCENES.len() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return true;
            }
            let next = capture.scene;
            self.apply_scene(next);
            if self.show_disconnected {
                super::reveal_disconnected(ctx);
            }
        } else if !capture.requested {
            capture.frames += 1;
            if capture.frames >= SETTLE_FRAMES {
                capture.requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        }
        ctx.request_repaint();
        false
    }
}

/// Binary PPM (P6): RGB, no alpha; the window background is opaque.
fn write_ppm(path: &std::path::Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let [width, height] = image.size;
    let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes.reserve(width * height * 3);
    for pixel in &image.pixels {
        bytes.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b()]);
    }
    std::fs::File::create(path)?.write_all(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppm_has_header_and_rgb_pixels() {
        let dir = std::env::temp_dir().join(format!("stage-info-ppm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.ppm");
        let image = egui::ColorImage::new([2, 1], egui::Color32::from_rgb(1, 2, 3));
        write_ppm(&path, &image).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"P6\n2 1\n255\n\x01\x02\x03\x01\x02\x03"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
