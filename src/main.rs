#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use clap::{Parser, ValueEnum};
use stage_info::{config::Config, gui, model, platform, report};
use std::{path::PathBuf, process::ExitCode};

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
enum Renderer {
    /// OpenGL, falling back to Direct3D 12 on Windows when OpenGL is unavailable.
    Auto,
    /// OpenGL only.
    Glow,
    /// Direct3D 12 through wgpu (Windows only).
    #[cfg(windows)]
    Wgpu,
}

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Show labelled example information instead of this computer's, for
    /// screenshots and debugging. Hidden from `--help`; there is no in-app switch.
    #[arg(long = "demo-data", hide = true)]
    demo: bool,
    /// Debug: save a screenshot of every demo scene as PPM into this folder, then exit.
    #[arg(long, hide = true, requires = "demo")]
    capture: Option<PathBuf>,
    /// Read preferences from this file instead of beside the executable.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Print a plain-text summary to standard output and exit without a window.
    #[arg(long)]
    print: bool,
    /// Graphics backend for the window.
    #[arg(long, value_enum, default_value = "auto")]
    renderer: Renderer,
}

/// `--config PATH`, or `stage-info.json` beside the executable.
fn config_location(args: &Args) -> Option<PathBuf> {
    match &args.config {
        Some(path) => Some(path.clone()),
        None => std::env::current_exe()
            .ok()
            .map(|path| path.with_file_name("stage-info.json")),
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    windows_startup::prepare();
    let args = Args::parse();

    if args.print {
        let config = config_location(&args)
            .and_then(|path| Config::load(&path, args.config.is_some()).ok())
            .unwrap_or_default();
        let snapshot = if args.demo {
            model::demo()
        } else {
            platform::collect_with(&platform::apps::specs(&config.applications))
        };
        let role = config.role;
        print!("{}", report::text(&snapshot, &role, args.demo));
        return if snapshot.networks.is_err() && snapshot.displays.is_err() {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }

    let config_path = config_location(&args);
    let mut config = match &config_path {
        Some(path) => Config::load(path, args.config.is_some()),
        None => Err("Cannot locate the executable to find stage-info.json".into()),
    };
    // A new copy without preferences takes a previous copy's (never with
    // example data or an explicit --config).
    let mut recovered = None;
    if let (Some(path), Ok(exe), false, None) = (
        &config_path,
        std::env::current_exe(),
        args.demo,
        &args.config,
    ) && config.is_ok()
        && let Some(found) = stage_info::recover::find(
            path,
            &exe,
            platform::autostart::other_copy().as_deref(),
            |key| std::env::var(key).ok(),
        )
    {
        config = Ok(found.config.clone());
        recovered = Some(found);
    }
    let renderer = match args.renderer {
        Renderer::Auto | Renderer::Glow => eframe::Renderer::Glow,
        #[cfg(windows)]
        Renderer::Wgpu => eframe::Renderer::Wgpu,
    };
    let demo = args.demo;
    let capture = args.capture.clone();
    let result = eframe::run_native(
        "Stage Info",
        eframe::NativeOptions {
            renderer,
            viewport: eframe::egui::ViewportBuilder::default()
                .with_app_id("stage-info")
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
                        .expect("embedded application icon must be a valid PNG"),
                )
                // Captures for the manual are taller, to show whole sections.
                .with_inner_size(if args.capture.is_some() {
                    [860.0, 1000.0]
                } else {
                    [760.0, 620.0]
                })
                .with_min_inner_size([420.0, 360.0]),
            ..Default::default()
        },
        Box::new(move |_| {
            let mut app = gui::App::new(config, config_path, demo);
            if let Some(found) = recovered {
                app.recovered(found);
            }
            Ok(Box::new(match capture {
                Some(dir) => app.with_capture(dir),
                None => app,
            }))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            #[cfg(windows)]
            if args.renderer == Renderer::Auto && windows_startup::relaunch_with_direct3d() {
                return ExitCode::SUCCESS;
            }
            let message = format!(
                "Stage Info could not open its window: {error}\n\n\
                 The graphics driver may not support OpenGL 2 (common in virtual machines \
                 and some remote desktop sessions).{}\n\n\
                 Text output still works: stage-info --print",
                if cfg!(windows) {
                    " Try: stage-info --renderer wgpu"
                } else {
                    ""
                }
            );
            #[cfg(windows)]
            windows_startup::error_dialog(&message);
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(windows)]
mod windows_startup {
    use windows::{
        Win32::{
            System::Console::{ATTACH_PARENT_PROCESS, AttachConsole},
            UI::{
                HiDpi::{
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
                },
                WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
            },
        },
        core::{HSTRING, w},
    };

    /// A GUI-subsystem program has no console: reuse the launching terminal so
    /// `--help`, `--version`, `--print` and argument errors are visible. Report
    /// physical pixels and true per-monitor scaling from the first call onwards.
    pub fn prepare() {
        // SAFETY: both calls only change process-wide settings; failure is harmless
        // (no parent console, or awareness already set by a manifest).
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    /// OpenGL failed: start again with Direct3D 12, which also works with the
    /// Microsoft Basic Display Adapter and in most remote desktop sessions.
    pub fn relaunch_with_direct3d() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let mut args: Vec<std::ffi::OsString> = Vec::new();
        let mut skip_value = false;
        for arg in std::env::args_os().skip(1) {
            if skip_value {
                skip_value = false;
                continue;
            }
            match arg.to_str() {
                Some("--renderer") => skip_value = true,
                Some(text) if text.starts_with("--renderer=") => {}
                _ => args.push(arg),
            }
        }
        std::process::Command::new(exe)
            .args(args)
            .args(["--renderer", "wgpu"])
            .spawn()
            .is_ok()
    }

    pub fn error_dialog(message: &str) {
        // SAFETY: both strings are valid, NUL-terminated UTF-16 for the call.
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(message),
                w!("Stage Info"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}
