#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use clap::Parser;
use stage_info::{config::Config, gui};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Preview clearly labelled example information; never collects live data.
    #[arg(long)]
    demo: bool,
    /// Read preferences from this file instead of beside the executable.
    #[arg(long)]
    config: Option<PathBuf>,
}

fn main() -> eframe::Result {
    let args = Args::parse();
    let config = match args.config {
        Some(path) => Config::load(&path, true),
        None => std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|path| Config::load(&path.with_file_name("stage-info.json"), false)),
    };
    eframe::run_native(
        "Stage Info",
        eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_app_id("stage-info")
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
                        .expect("embedded application icon must be a valid PNG"),
                )
                .with_inner_size([780.0, 640.0])
                .with_min_inner_size([420.0, 360.0]),
            ..Default::default()
        },
        Box::new(move |_| Ok(Box::new(gui::App::new(config, args.demo)))),
    )
}
