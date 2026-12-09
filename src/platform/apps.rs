//! Show applications: a fixed catalog plus the applications the user adds,
//! detection by process name, health checks, and launching or relaunching the
//! entries the user allows (only PowerPoint Video Monitor by default).
//!
//! This is not a task manager. Only catalog entries and the user's own list
//! (preferences `applications`) are ever reported; nothing else is shown,
//! closed or started. Native process listing,
//! starting and closing sit behind [`Backend`], so the relaunch state machine
//! ([`Job`]) is tested with a fake on every host.
use crate::{
    config::AppSetting,
    model::{AppCategory, AppHealth, LaunchableApp, RunningApp, Section},
};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Catalog id of PowerPoint Video Monitor, the main launchable entry.
pub const PPT_VIDEO_MONITOR: &str = "powerpoint-video-monitor";
/// Most applications reported or accepted from another machine.
pub const MAX_APPS: usize = 64;
/// Longest application name or title kept, in characters.
pub const MAX_APP_TEXT: usize = 64;
/// How long a relaunch waits for a graceful close before offering to end it.
pub const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// A health check an entry supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthCheck {
    /// `GET http://127.0.0.1:<port>/status`, port 18080 or `PPT_VIDEO_PORT`
    /// (see beffroi-tools `docs/interfaces/powerpoint-video-status.md`).
    PptVideoStatus,
}

/// One known show application.
#[derive(Debug)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub category: AppCategory,
    /// Windows executable names, matched case-insensitively.
    pub windows: &'static [&'static str],
    /// Linux process names (`/proc/<pid>/comm`, at most 15 bytes).
    pub linux: &'static [&'static str],
    pub health: Option<HealthCheck>,
    /// May be launched and relaunched (locally, and remotely with consent).
    /// Everything else is status only and is never closed or ended.
    pub launchable: bool,
    /// Usual install folders, `/`-separated and relative to the program
    /// folders (`%ProgramFiles%`, `%ProgramFiles(x86)%`, `%ProgramW6432%`,
    /// `%LOCALAPPDATA%\Programs`, `%APPDATA%`), newest version first.
    pub folders: &'static [&'static str],
}

/// Version of the catalog below; bump when entries change meaning.
pub const CATALOG_VERSION: u32 = 1;

/// The catalog. Sources for executable names are cited per entry; entries
/// whose names are only confirmed by third-party listings say so, and are
/// part of the hardware checklist in `docs/plan.md`.
pub const CATALOG: &[CatalogEntry] = &[
    // This repository: crates/powerpoint-video-monitor ([[bin]] name).
    CatalogEntry {
        id: PPT_VIDEO_MONITOR,
        name: "PowerPoint Video Monitor",
        category: AppCategory::StageTools,
        windows: &["powerpoint-video-monitor.exe"],
        linux: &[],
        health: Some(HealthCheck::PptVideoStatus),
        launchable: true,
        folders: &[],
    },
    // Microsoft documents POWERPNT.EXE as PowerPoint's executable
    // (https://learn.microsoft.com/office/troubleshoot/... command-line switches).
    CatalogEntry {
        id: "powerpoint",
        name: "PowerPoint",
        category: AppCategory::Presentation,
        windows: &["powerpnt.exe"],
        linux: &[],
        health: None,
        launchable: false,
        folders: &[
            // Click-to-Run (Microsoft 365, 2016–2024; 2013 used Office15).
            "Microsoft Office/root/Office16",
            "Microsoft Office/root/Office15",
            // MSI installs: 2016/2019, 2013, 2010, 2007, 2003.
            "Microsoft Office/Office16",
            "Microsoft Office/Office15",
            "Microsoft Office/Office14",
            "Microsoft Office/Office12",
            "Microsoft Office/OFFICE11",
        ],
    },
    // Names used by companion-modules/media-player-classic (setup.py launcher).
    CatalogEntry {
        id: "mpc-hc",
        name: "MPC-HC",
        category: AppCategory::Playback,
        windows: &["mpc-hc64.exe", "mpc-hc.exe"],
        linux: &[],
        health: None,
        launchable: false,
        folders: &[
            "MPC-HC",
            "MPC-HC64",
            "K-Lite Codec Pack/MPC-HC64",
            "K-Lite Codec Pack/MPC-HC",
        ],
    },
    // VideoLAN: vlc.exe on Windows, `vlc` on Linux.
    CatalogEntry {
        id: "vlc",
        name: "VLC",
        category: AppCategory::Playback,
        windows: &["vlc.exe"],
        linux: &["vlc"],
        health: None,
        launchable: false,
        folders: &["VideoLAN/VLC"],
    },
    // vMix: vMix64.exe (64-bit) and vMix.exe; named in vMix forum firewall
    // threads, not in vendor documentation: confirm on hardware.
    CatalogEntry {
        id: "vmix",
        name: "vMix",
        category: AppCategory::Streaming,
        windows: &["vmix64.exe", "vmix.exe"],
        linux: &[],
        health: None,
        launchable: false,
        folders: &["vMix"],
    },
    // Bitfocus Companion: Companion.exe (third-party installer listings,
    // `Get-Process Companion` in deployment guides).
    CatalogEntry {
        id: "companion",
        name: "Companion",
        category: AppCategory::ShowControl,
        windows: &["companion.exe"],
        linux: &["companion"],
        health: None,
        launchable: false,
        folders: &["Companion", "Bitfocus Companion"],
    },
    // OBS Studio: bin\64bit\obs64.exe on Windows, `obs` on Linux.
    CatalogEntry {
        id: "obs",
        name: "OBS Studio",
        category: AppCategory::Streaming,
        windows: &["obs64.exe"],
        linux: &["obs"],
        health: None,
        launchable: false,
        folders: &["obs-studio/bin/64bit"],
    },
    // Resolume: Arena.exe (Resolume forum event logs); Avenue.exe by the same
    // convention (C:\Program Files\Resolume Avenue): confirm on hardware.
    CatalogEntry {
        id: "resolume",
        name: "Resolume",
        category: AppCategory::Playback,
        windows: &["arena.exe", "avenue.exe"],
        linux: &[],
        health: None,
        launchable: false,
        folders: &["Resolume Arena", "Resolume Avenue"],
    },
    // Renewed Vision ProPresenter: ProPresenter.exe in
    // C:\Program Files\Renewed Vision\ProPresenter.
    CatalogEntry {
        id: "propresenter",
        name: "ProPresenter",
        category: AppCategory::Presentation,
        windows: &["propresenter.exe"],
        linux: &[],
        health: None,
        launchable: false,
        folders: &["Renewed Vision/ProPresenter"],
    },
    // pympress (Python): its console script is named `pympress`.
    CatalogEntry {
        id: "pympress",
        name: "pympress",
        category: AppCategory::Presentation,
        windows: &["pympress.exe"],
        linux: &["pympress"],
        health: None,
        launchable: false,
        folders: &["pympress"],
    },
    // Zoom Workplace for Windows: Zoom.exe.
    CatalogEntry {
        id: "zoom",
        name: "Zoom",
        category: AppCategory::Streaming,
        windows: &["zoom.exe"],
        linux: &["zoom"],
        health: None,
        launchable: false,
        folders: &["Zoom/bin"],
    },
];

pub fn entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

/// A show application as this computer handles it: a catalog entry with the
/// user's settings applied, or an application the user added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSpec {
    pub id: String,
    pub name: String,
    pub category: AppCategory,
    /// Windows executable names, matched case-insensitively.
    pub windows: Vec<String>,
    /// Linux process names (`comm`, at most 15 bytes).
    pub linux: Vec<String>,
    pub health: Option<HealthCheck>,
    /// Reported when running.
    pub monitor: bool,
    /// Offered to start and restart (locally, and remotely with consent).
    pub launchable: bool,
    /// Other machines' requests for it are accepted without asking here
    /// (its own setting; see `Config::auto_accepts`).
    pub auto_accept: bool,
    /// Where the user says the executable is; `None` means search.
    pub path: Option<PathBuf>,
    /// Added by the user rather than from the catalog.
    pub custom: bool,
}

impl AppSpec {
    /// A catalog entry with its defaults.
    pub fn from_entry(entry: &CatalogEntry) -> Self {
        Self {
            id: entry.id.into(),
            name: entry.name.into(),
            category: entry.category,
            windows: entry.windows.iter().map(|n| (*n).to_string()).collect(),
            linux: entry.linux.iter().map(|n| (*n).to_string()).collect(),
            health: entry.health,
            monitor: true,
            launchable: entry.launchable,
            auto_accept: false,
            path: None,
            custom: false,
        }
    }

    /// An application the user added; `None` when it lacks a name or process.
    pub fn from_setting(setting: &AppSetting) -> Option<Self> {
        let process = setting.process_name()?;
        let stem = process
            .strip_suffix(".exe")
            .or_else(|| process.strip_suffix(".EXE"))
            .unwrap_or(&process)
            .to_string();
        let windows = if process.to_ascii_lowercase().ends_with(".exe") {
            process.clone()
        } else {
            format!("{process}.exe")
        };
        // Linux keeps the first 15 bytes of a process name in `comm`.
        let mut linux = stem;
        while linux.len() > 15 {
            linux.pop();
        }
        Some(Self {
            id: setting.id.clone(),
            name: setting.name.clone()?.trim().to_string(),
            category: setting.category.unwrap_or_default(),
            windows: vec![windows],
            linux: vec![linux],
            health: None,
            monitor: setting.monitor,
            launchable: setting.launch.unwrap_or(false),
            auto_accept: setting.auto_accept,
            path: setting.path.as_deref().map(PathBuf::from),
            custom: true,
        })
    }

    /// Executable name used to search for it on Windows.
    pub fn executable(&self) -> Option<&str> {
        self.windows.first().map(String::as_str)
    }
}

/// Every application this computer knows: the catalog with the user's
/// settings applied, then the user's own applications, in that order.
pub fn specs(settings: &[AppSetting]) -> Vec<AppSpec> {
    let mut out: Vec<AppSpec> = CATALOG
        .iter()
        .map(|entry| {
            let mut spec = AppSpec::from_entry(entry);
            if let Some(setting) = settings.iter().find(|s| s.id == entry.id) {
                spec.monitor = setting.monitor;
                spec.launchable = setting.launch.unwrap_or(entry.launchable);
                spec.auto_accept = setting.auto_accept;
                spec.path = setting.path.as_deref().map(PathBuf::from);
            }
            spec
        })
        .collect();
    out.extend(
        settings
            .iter()
            .filter(|s| entry(&s.id).is_none())
            .filter_map(AppSpec::from_setting),
    );
    out
}

/// The catalog with its defaults.
pub fn default_specs() -> Vec<AppSpec> {
    specs(&[])
}

/// Count monitored applications in a list of process names (case-insensitive,
/// Windows names with their `.exe`). Unknown processes are ignored.
pub fn classify(processes: &[String], windows: bool, specs: &[AppSpec]) -> Vec<RunningApp> {
    specs
        .iter()
        .filter(|spec| spec.monitor)
        .filter_map(|spec| {
            let names = if windows { &spec.windows } else { &spec.linux };
            let count = processes
                .iter()
                .filter(|p| names.iter().any(|n| p.eq_ignore_ascii_case(n)))
                .count();
            (count > 0).then(|| RunningApp {
                id: spec.id.clone(),
                name: bound(&spec.name),
                category: spec.category,
                instances: u32::try_from(count).unwrap_or(u32::MAX),
                ..RunningApp::default()
            })
        })
        .collect()
}

/// Interpret a PowerPoint Video Monitor status answer: health, a detail, and
/// the followed presentation name (the title, shared only when opted in).
pub fn ppt_video_health(
    body: Result<String, String>,
    port: u16,
) -> (AppHealth, String, Option<String>) {
    let Ok(body) = body else {
        return (
            AppHealth::NotAnswering,
            format!("not answering on :{port}"),
            None,
        );
    };
    match serde_json::from_str::<serde_json::Value>(&body) {
        Ok(value) if value.is_object() => {
            let title = value
                .get("presentationName")
                .and_then(serde_json::Value::as_str)
                .map(bound)
                .filter(|t| !t.is_empty());
            (AppHealth::Answering, format!("answering on :{port}"), title)
        }
        _ => (
            AppHealth::NotAnswering,
            format!("unexpected answer on :{port}"),
            None,
        ),
    }
}

fn bound(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_APP_TEXT)
        .collect()
}

/// Bound applications received from another machine.
pub fn bound_received(apps: &mut Vec<RunningApp>) {
    apps.truncate(MAX_APPS);
    for app in apps {
        app.id = bound(&app.id);
        app.name = bound(&app.name);
        app.title = app.title.as_deref().map(bound);
        app.health_detail = app.health_detail.as_deref().map(bound);
    }
}

/// Port of the local PowerPoint Video Monitor (`PPT_VIDEO_PORT` overrides).
pub fn ppt_video_port() -> u16 {
    std::env::var("PPT_VIDEO_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .filter(|p| *p != 0)
        .unwrap_or(18080)
}

/// One bounded HTTP/1.0 GET of `/status` on this computer.
pub fn http_status(port: u16) -> Result<String, String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let timeout = Duration::from_millis(700);
    let mut stream = TcpStream::connect_timeout(&address, timeout).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout)))
        .and_then(|()| stream.write_all(b"GET /status HTTP/1.0\r\nHost: localhost\r\n\r\n"))
        .map_err(|e| e.to_string())?;
    let mut reply = Vec::new();
    stream
        .take(64 * 1024)
        .read_to_end(&mut reply)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&reply);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("no HTTP answer")?;
    if !head.starts_with("HTTP/1.") || head.split(' ').nth(1) != Some("200") {
        return Err("HTTP error".into());
    }
    Ok(body.to_string())
}

/// Applications other machines may ask this one to start (with consent).
pub fn launchable(specs: &[AppSpec]) -> Vec<LaunchableApp> {
    specs
        .iter()
        .filter(|spec| spec.monitor && spec.launchable)
        .take(MAX_APPS)
        .map(|spec| LaunchableApp {
            id: spec.id.clone(),
            name: bound(&spec.name),
        })
        .collect()
}

/// Read running monitored applications and run their health checks. Blocking.
pub fn collect(specs: &[AppSpec]) -> Section<Vec<RunningApp>> {
    let processes = process_names()?;
    let mut apps = classify(&processes, cfg!(windows), specs);
    for app in &mut apps {
        if specs.iter().find(|s| s.id == app.id).and_then(|s| s.health)
            == Some(HealthCheck::PptVideoStatus)
        {
            let port = ppt_video_port();
            let (health, detail, title) = ppt_video_health(http_status(port), port);
            app.health = Some(health);
            app.health_detail = Some(detail);
            app.title = title;
        }
    }
    Ok(apps)
}

#[cfg(windows)]
fn process_names() -> Result<Vec<String>, String> {
    Ok(native::processes()?
        .into_iter()
        .map(|(_, name)| name)
        .collect())
}

#[cfg(target_os = "linux")]
fn process_names() -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir("/proc").map_err(|e| format!("Cannot read /proc: {e}"))?;
    Ok(entries
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
        .map(|name| name.trim_end().to_string())
        .collect())
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_names() -> Result<Vec<String>, String> {
    Err(format!(
        "Show applications are not detected on {} yet.",
        std::env::consts::OS
    ))
}

// ------------------------------------------------------------ launching

/// Native operations needed to launch and relaunch catalog entries.
pub trait Backend {
    /// Process ids running one of the entry's executables.
    fn pids(&self, entry: &AppSpec) -> Vec<u32>;
    /// Where the entry's executable is installed, if found.
    fn locate(&self, entry: &AppSpec) -> Option<PathBuf>;
    /// Start the executable directly (no shell), without arguments.
    fn start(&self, path: &Path) -> Result<(), String>;
    /// Ask the process to close (`WM_CLOSE` to its windows).
    fn close(&self, pid: u32) -> Result<(), String>;
    /// End the process.
    fn terminate(&self, pid: u32) -> Result<(), String>;
}

/// Launching works on Windows only in this version.
pub const LAUNCH_SUPPORTED: bool = cfg!(windows);

/// Where a launch or relaunch stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Asked to close; waiting until the deadline.
    Closing {
        until: Instant,
    },
    /// Still running after the graceful close: needs a second confirmation.
    AskTerminate,
    /// Started from this path.
    Started(PathBuf),
    Failed(String),
    Cancelled,
}

/// One launch or relaunch of a launchable application.
#[derive(Debug)]
pub struct Job {
    pub entry: AppSpec,
    pub phase: Phase,
}

impl Job {
    fn failed(entry: &AppSpec, reason: impl Into<String>) -> Self {
        Self {
            entry: entry.clone(),
            phase: Phase::Failed(reason.into()),
        }
    }

    fn start(entry: &AppSpec, backend: &dyn Backend) -> Phase {
        match backend.locate(entry) {
            None if entry.path.is_some() => Phase::Failed(format!(
                "{} was not found at {}",
                entry.name,
                entry.path.as_deref().unwrap_or(Path::new("")).display()
            )),
            None => Phase::Failed(format!(
                "{} was not found beside Stage Info, in Config Central, in the program \
                 folders, or in Downloads, Documents or Desktop",
                entry.name
            )),
            Some(path) => match backend.start(&path) {
                Ok(()) => Phase::Started(path),
                Err(error) => Phase::Failed(format!("Could not start {}: {error}", entry.name)),
            },
        }
    }

    /// Start an entry that is not running.
    pub fn launch(entry: &AppSpec, backend: &dyn Backend) -> Self {
        if !entry.launchable {
            return Self::failed(entry, format!("{} is status only", entry.name));
        }
        if !backend.pids(entry).is_empty() {
            return Self::failed(entry, format!("{} is already running", entry.name));
        }
        Self {
            entry: entry.clone(),
            phase: Self::start(entry, backend),
        }
    }

    /// After the first confirmation: ask every instance to close, or start it
    /// at once when none is running.
    pub fn relaunch(entry: &AppSpec, backend: &dyn Backend, now: Instant) -> Self {
        if !entry.launchable {
            return Self::failed(
                entry,
                format!("{} is never closed by Stage Info", entry.name),
            );
        }
        let pids = backend.pids(entry);
        if pids.is_empty() {
            return Self {
                entry: entry.clone(),
                phase: Self::start(entry, backend),
            };
        }
        for pid in pids {
            // A failed close is caught by the deadline below.
            let _ = backend.close(pid);
        }
        Self {
            entry: entry.clone(),
            phase: Phase::Closing {
                until: now + CLOSE_TIMEOUT,
            },
        }
    }

    /// Advance while closing: start when closed, ask to end it after the deadline.
    pub fn tick(&mut self, backend: &dyn Backend, now: Instant) {
        if let Phase::Closing { until } = self.phase {
            if backend.pids(&self.entry).is_empty() {
                self.phase = Self::start(&self.entry, backend);
            } else if now >= until {
                self.phase = Phase::AskTerminate;
            }
        }
    }

    /// After the second explicit confirmation: end the processes and start again.
    pub fn terminate_confirmed(&mut self, backend: &dyn Backend) {
        if self.phase != Phase::AskTerminate || !self.entry.launchable {
            return;
        }
        for pid in backend.pids(&self.entry) {
            if let Err(error) = backend.terminate(pid) {
                self.phase = Phase::Failed(format!("Could not end {}: {error}", self.entry.name));
                return;
            }
        }
        self.phase = Self::start(&self.entry, backend);
    }

    pub fn cancel(&mut self) {
        if matches!(self.phase, Phase::Closing { .. } | Phase::AskTerminate) {
            self.phase = Phase::Cancelled;
        }
    }

    pub fn finished(&self) -> bool {
        matches!(
            self.phase,
            Phase::Started(_) | Phase::Failed(_) | Phase::Cancelled
        )
    }

    /// One-line progress for the window and for remote requesters.
    pub fn message(&self) -> String {
        let name = &self.entry.name;
        match &self.phase {
            Phase::Closing { .. } => format!("Asked {name} to close…"),
            Phase::AskTerminate => format!("{name} did not close. End it?"),
            Phase::Started(path) => format!("Started {name} from {}", path.display()),
            Phase::Failed(reason) => reason.clone(),
            Phase::Cancelled => format!("Relaunch of {name} cancelled"),
        }
    }
}

/// The platform backend: Windows only; elsewhere nothing is found or started.
pub fn backend() -> Box<dyn Backend> {
    #[cfg(windows)]
    {
        Box::new(native::Windows)
    }
    #[cfg(not(windows))]
    {
        Box::new(Unsupported)
    }
}

#[cfg(not(windows))]
struct Unsupported;

#[cfg(not(windows))]
impl Backend for Unsupported {
    fn pids(&self, _: &AppSpec) -> Vec<u32> {
        Vec::new()
    }
    fn locate(&self, _: &AppSpec) -> Option<PathBuf> {
        None
    }
    fn start(&self, _: &Path) -> Result<(), String> {
        Err("launching is only available on Windows".into())
    }
    fn close(&self, _: u32) -> Result<(), String> {
        Err("launching is only available on Windows".into())
    }
    fn terminate(&self, _: u32) -> Result<(), String> {
        Err("launching is only available on Windows".into())
    }
}

/// Candidate install locations, most specific first: beside Stage Info (the
/// portable bundle), a sibling folder named after the entry, the per-user and
/// machine-wide program folders, then the catalog entry's usual install
/// folders ([`CatalogEntry::folders`]) under each program folder.
pub fn candidate_paths(
    exe: &str,
    id: &str,
    name: &str,
    beside: Option<&Path>,
    env: &impl Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = beside {
        out.push(dir.join(exe));
        if let Some(parent) = dir.parent() {
            out.push(parent.join(id).join(exe));
        }
    }
    if let Some(local) = env("LOCALAPPDATA") {
        out.push(PathBuf::from(&local).join("Programs").join(name).join(exe));
        out.push(PathBuf::from(&local).join("Programs").join(id).join(exe));
    }
    // A 32-bit process sees `ProgramFiles` as the x86 folder; `ProgramW6432`
    // is the 64-bit one.
    let mut roots: Vec<PathBuf> = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(dir) = env(key) {
            let dir = PathBuf::from(dir);
            if !roots.contains(&dir) {
                out.push(dir.join(name).join(exe));
                out.push(dir.join(id).join(exe));
                roots.push(dir);
            }
        }
    }
    if let Some(local) = env("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs"));
    }
    if let Some(roaming) = env("APPDATA") {
        roots.push(PathBuf::from(roaming));
    }
    let folders = entry(id).map_or(&[][..], |e| e.folders);
    for folder in folders {
        for root in &roots {
            let mut path = root.clone();
            path.extend(folder.split('/'));
            path.push(exe);
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// Config Central keeps each portable application under
/// `<data root>/apps/<source>/<id>/`, with `current.json` naming the active
/// version folder and the executable inside it. Returns every receipt's
/// executable that exists; malformed or escaping receipts are skipped.
pub fn config_central_executables(data_root: &Path, id: &str) -> Vec<PathBuf> {
    let Ok(sources) = std::fs::read_dir(data_root.join("apps")) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for source in sources.flatten() {
        let root = source.path().join(id);
        let Ok(text) = std::fs::read_to_string(root.join("current.json")) else {
            continue;
        };
        if let Some(relative) = receipt_executable(text.trim_start_matches('\u{feff}')) {
            let path = root.join(relative);
            if path.is_file() {
                found.push(path);
            }
        }
    }
    found
}

/// The executable named by a Config Central receipt (schema 1), relative to
/// the application folder, or `None` when the receipt is not understood or
/// would point outside it.
pub fn receipt_executable(text: &str) -> Option<PathBuf> {
    let receipt: serde_json::Value = serde_json::from_str(text).ok()?;
    if receipt.get("schemaVersion")?.as_u64()? != 1 {
        return None;
    }
    let directory = receipt.get("directory")?.as_str()?;
    let executable = receipt.get("executable")?.as_str()?;
    if !directory.starts_with("versions/") {
        return None;
    }
    let mut path = PathBuf::new();
    for part in directory.split('/').chain(executable.split(['/', '\\'])) {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Most folders visited by one [`search_folders`] call, so a huge Downloads
/// folder cannot stall a launch.
pub const SEARCH_BUDGET: usize = 4000;

/// Copies of `exe` under `roots`, at most `max_depth` folders deep, newest
/// first. Links and junctions are not followed; at most `budget` folders are read.
pub fn search_folders(
    roots: &[PathBuf],
    exe: &str,
    max_depth: usize,
    budget: usize,
) -> Vec<PathBuf> {
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> =
        roots.iter().map(|root| (root.clone(), 0)).collect();
    let mut visited = 0;
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    while let Some((dir, depth)) = queue.pop_front() {
        if visited >= budget {
            break;
        }
        visited += 1;
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            if kind.is_dir() {
                let hidden = name.to_string_lossy().starts_with('.');
                if depth < max_depth && !hidden {
                    queue.push_back((entry.path(), depth + 1));
                }
            } else if kind.is_file() && name.to_string_lossy().eq_ignore_ascii_case(exe) {
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                found.push((modified, entry.path()));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, path)| path).collect()
}

/// The user's Downloads, Documents and Desktop folders (also their OneDrive
/// copies), where a downloaded archive is often extracted.
pub fn user_folders(env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for base in [env("USERPROFILE"), env("HOME"), env("OneDrive")]
        .into_iter()
        .flatten()
    {
        for name in ["Downloads", "Documents", "Desktop"] {
            let path = PathBuf::from(&base).join(name);
            if !out.contains(&path) {
                out.push(path);
            }
        }
    }
    out
}

/// Where an application's executable is: the user's location when set (and
/// only there), otherwise [`locate_in`] by each of its executable names in
/// turn (`mpc-hc64.exe`, then `mpc-hc.exe`).
pub fn locate_spec(
    spec: &AppSpec,
    beside: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    if let Some(path) = &spec.path {
        return path.is_file().then(|| path.clone());
    }
    spec.windows
        .iter()
        .find_map(|exe| locate_in(exe, &spec.id, &spec.name, beside, &env))
}

/// Where `exe` is, looking in order: the fixed [`candidate_paths`], Config
/// Central's portable installs, then a bounded search of the user's folders
/// (newest copy wins).
pub fn locate_in(
    exe: &str,
    id: &str,
    name: &str,
    beside: Option<&Path>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    if let Some(path) = candidate_paths(exe, id, name, beside, &env)
        .into_iter()
        .find(|p| p.is_file())
    {
        return Some(path);
    }
    if let Some(local) = env("LOCALAPPDATA")
        && let Some(path) = config_central_executables(&Path::new(&local).join("ConfigCentral"), id)
            .into_iter()
            .next()
    {
        return Some(path);
    }
    search_folders(&user_folders(&env), exe, 3, SEARCH_BUDGET)
        .into_iter()
        .next()
}

#[cfg(windows)]
mod native {
    use super::{AppSpec, Backend, locate_spec};
    use std::{
        os::windows::ffi::OsStrExt,
        path::{Path, PathBuf},
    };
    use windows::{
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM, WPARAM},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                    TH32CS_SNAPPROCESS,
                },
                Threading::{
                    CreateProcessW, OpenProcess, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
                    PROCESS_TERMINATE, STARTUPINFOW, TerminateProcess,
                },
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
            },
        },
        core::{BOOL, PCWSTR, PWSTR},
    };

    /// Every process as (pid, executable name).
    pub fn processes() -> Result<Vec<(u32, String)>, String> {
        // SAFETY: plain Toolhelp calls; the entry has its size set and the
        // handle is closed on every path.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
                .map_err(|e| format!("Cannot list processes: {e}"))?;
            let mut entry = PROCESSENTRY32W {
                dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0),
                ..Default::default()
            };
            let mut out = Vec::new();
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                out.push((
                    entry.th32ProcessID,
                    String::from_utf16_lossy(&entry.szExeFile[..end]),
                ));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
            Ok(out)
        }
    }

    pub struct Windows;

    unsafe extern "system" fn close_windows_of(window: HWND, pid: LPARAM) -> BOOL {
        let mut owner = 0u32;
        // SAFETY: valid window handle from EnumWindows and a writable u32.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut owner));
            if i64::from(owner) == pid.0 as i64 {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        BOOL(1)
    }

    impl Backend for Windows {
        fn pids(&self, entry: &AppSpec) -> Vec<u32> {
            processes()
                .unwrap_or_default()
                .into_iter()
                .filter(|(_, name)| entry.windows.iter().any(|n| name.eq_ignore_ascii_case(n)))
                .map(|(pid, _)| pid)
                .collect()
        }

        fn locate(&self, entry: &AppSpec) -> Option<PathBuf> {
            let beside = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf));
            locate_spec(entry, beside.as_deref(), |key| std::env::var(key).ok())
        }

        fn start(&self, path: &Path) -> Result<(), String> {
            let wide = |p: &std::ffi::OsStr| -> Vec<u16> {
                p.encode_wide().chain(std::iter::once(0)).collect()
            };
            let application = wide(path.as_os_str());
            let mut command: Vec<u16> = format!("\"{}\"", path.display())
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let directory = path.parent().map(|d| wide(d.as_os_str()));
            let startup = STARTUPINFOW {
                cb: u32::try_from(std::mem::size_of::<STARTUPINFOW>()).unwrap_or(0),
                ..Default::default()
            };
            let mut info = PROCESS_INFORMATION::default();
            // SAFETY: all strings are NUL-terminated buffers that outlive the call;
            // no shell is involved and no handles are inherited.
            unsafe {
                CreateProcessW(
                    PCWSTR(application.as_ptr()),
                    Some(PWSTR(command.as_mut_ptr())),
                    None,
                    None,
                    false,
                    PROCESS_CREATION_FLAGS(0),
                    None,
                    directory
                        .as_ref()
                        .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                    &startup,
                    &mut info,
                )
                .map_err(|e| e.to_string())?;
                let _ = CloseHandle(info.hThread);
                let _ = CloseHandle(info.hProcess);
            }
            Ok(())
        }

        fn close(&self, pid: u32) -> Result<(), String> {
            // SAFETY: the callback only reads the window's owner and posts WM_CLOSE.
            unsafe { EnumWindows(Some(close_windows_of), LPARAM(pid as isize)) }
                .map_err(|e| e.to_string())
        }

        fn terminate(&self, pid: u32) -> Result<(), String> {
            // SAFETY: the handle is checked and closed.
            unsafe {
                let handle =
                    OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| e.to_string())?;
                let result = TerminateProcess(handle, 1).map_err(|e| e.to_string());
                let _ = CloseHandle(handle);
                result
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn catalog_ids_are_unique_and_only_ppt_video_monitor_is_launchable() {
        for (index, entry) in CATALOG.iter().enumerate() {
            assert!(CATALOG[..index].iter().all(|e| e.id != entry.id));
            assert!(
                crate::discovery::wire::is_capability(entry.id),
                "{}",
                entry.id
            );
            assert!(entry.windows.iter().all(|n| *n == n.to_ascii_lowercase()));
            assert!(entry.linux.iter().all(|n| n.len() <= 15));
        }
        let launchable: Vec<_> = CATALOG
            .iter()
            .filter(|e| e.launchable)
            .map(|e| e.id)
            .collect();
        assert_eq!(launchable, [PPT_VIDEO_MONITOR]);
        assert!(entry("powerpoint").is_some() && entry("nope").is_none());
    }

    #[test]
    fn fixture_process_lists_are_classified() {
        let processes: Vec<String> = [
            "System",
            "POWERPNT.EXE",
            "powerpoint-video-monitor.exe",
            "MPC-HC64.exe",
            "mpc-hc.exe",
            "explorer.exe",
            "vMix64.exe",
        ]
        .map(String::from)
        .to_vec();
        let apps = classify(&processes, true, &default_specs());
        let ids: Vec<_> = apps.iter().map(|a| (a.id.as_str(), a.instances)).collect();
        assert_eq!(
            ids,
            [
                (PPT_VIDEO_MONITOR, 1),
                ("powerpoint", 1),
                ("mpc-hc", 2),
                ("vmix", 1)
            ]
        );
        let linux = classify(
            &["vlc".into(), "obs".into(), "bash".into()],
            false,
            &default_specs(),
        );
        assert_eq!(linux.len(), 2);
        assert!(classify(&[], true, &default_specs()).is_empty());
    }

    #[test]
    fn settings_hide_locate_and_add_applications() {
        let settings = [
            AppSetting {
                id: "zoom".into(),
                monitor: false,
                ..AppSetting::default()
            },
            AppSetting {
                id: "vlc".into(),
                monitor: true,
                launch: Some(true),
                path: Some(r"D:\Tools\vlc.exe".into()),
                ..AppSetting::default()
            },
            AppSetting {
                id: "custom-millumin".into(),
                monitor: true,
                launch: Some(true),
                name: Some("Millumin".into()),
                process: Some("Millumin".into()),
                category: Some(AppCategory::Playback),
                ..AppSetting::default()
            },
            AppSetting {
                id: "custom-long".into(),
                monitor: true,
                name: Some("Long".into()),
                path: Some("/opt/tools/a-very-long-process-name.exe".into()),
                ..AppSetting::default()
            },
        ];
        let specs = specs(&settings);
        let find = |id: &str| specs.iter().find(|s| s.id == id).unwrap();
        assert!(!find("zoom").monitor);
        assert!(find("vlc").launchable);
        assert_eq!(
            find("vlc").path.as_deref(),
            Some(Path::new(r"D:\Tools\vlc.exe"))
        );
        assert!(find(PPT_VIDEO_MONITOR).launchable, "catalog default kept");
        let millumin = find("custom-millumin");
        assert!(millumin.custom && millumin.launchable);
        assert_eq!(millumin.windows, ["Millumin.exe"]);
        assert_eq!(millumin.linux, ["Millumin"]);
        // Linux keeps 15 bytes of a process name; the path names the process.
        assert_eq!(find("custom-long").linux, ["a-very-long-pro"]);
        assert_eq!(
            find("custom-long").windows,
            ["a-very-long-process-name.exe"]
        );

        let processes = ["zoom.exe", "MILLUMIN.EXE", "vlc.exe"].map(String::from);
        let running: Vec<_> = classify(&processes, true, &specs)
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(
            running,
            ["vlc", "custom-millumin"],
            "hidden zoom is not reported"
        );
        let offered: Vec<_> = launchable(&specs).into_iter().map(|a| a.name).collect();
        assert_eq!(offered, ["PowerPoint Video Monitor", "VLC", "Millumin"]);

        // A configured location is the only place looked at.
        let missing = AppSpec {
            path: Some("/nowhere/x.exe".into()),
            ..find("vlc").clone()
        };
        assert_eq!(locate_spec(&missing, None, |_: &str| None), None);
        let fake = Fake {
            installed: false,
            ..Fake::default()
        };
        assert!(
            Job::launch(&missing, &fake)
                .message()
                .contains("not found at /nowhere/x.exe")
        );
    }

    #[test]
    fn ppt_video_health_is_interpreted() {
        let (health, detail, title) = ppt_video_health(
            Ok(r#"{"running":true,"presentationName":"Keynote.pptx"}"#.into()),
            18080,
        );
        assert_eq!(health, AppHealth::Answering);
        assert_eq!(detail, "answering on :18080");
        assert_eq!(title.as_deref(), Some("Keynote.pptx"));
        let (health, detail, _) = ppt_video_health(Err("refused".into()), 9000);
        assert_eq!(
            (health, detail.as_str()),
            (AppHealth::NotAnswering, "not answering on :9000")
        );
        let (health, _, title) = ppt_video_health(Ok("<html>".into()), 1);
        assert_eq!((health, title), (AppHealth::NotAnswering, None));
        let (_, _, title) = ppt_video_health(Ok(r#"{"presentationName":""}"#.into()), 1);
        assert_eq!(title, None);
    }

    #[test]
    fn received_apps_are_bounded() {
        let mut apps = vec![
            RunningApp {
                name: "N".repeat(500),
                title: Some("t\u{7}".into()),
                ..RunningApp::default()
            };
            100
        ];
        bound_received(&mut apps);
        assert_eq!(apps.len(), MAX_APPS);
        assert_eq!(apps[0].name.len(), MAX_APP_TEXT);
        assert_eq!(apps[0].title.as_deref(), Some("t"));
    }

    #[test]
    fn health_check_reads_a_local_http_status() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for answer in [
                "HTTP/1.1 200 OK\r\n\r\n{\"presentationName\":\"A.pptx\"}",
                "HTTP/1.1 404 Not Found\r\n\r\n{}",
                "garbage",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0u8; 256];
                let _ = stream.read(&mut buffer);
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        assert!(http_status(port).unwrap().contains("A.pptx"));
        assert!(http_status(port).is_err());
        assert!(http_status(port).is_err());
        server.join().unwrap();
    }

    #[test]
    fn candidate_paths_cover_portable_and_installed_locations() {
        let paths = candidate_paths(
            "x.exe",
            "x-id",
            "X App",
            Some(Path::new("/bundle/stage-info")),
            &|key: &str| (key == "ProgramFiles").then(|| "/pf".to_string()),
        );
        assert_eq!(paths[0], Path::new("/bundle/stage-info/x.exe"));
        assert_eq!(paths[1], Path::new("/bundle/x-id/x.exe"));
        assert!(paths.contains(&PathBuf::from("/pf/X App/x.exe")));
    }

    #[test]
    fn catalog_install_folders_cover_known_versions() {
        let env = |key: &str| match key {
            "ProgramFiles" | "ProgramW6432" => Some("/pf".to_string()),
            "ProgramFiles(x86)" => Some("/pf86".to_string()),
            "APPDATA" => Some("/roaming".to_string()),
            _ => None,
        };
        let ppt = candidate_paths("POWERPNT.EXE", "powerpoint", "PowerPoint", None, &env);
        for path in [
            "/pf/Microsoft Office/root/Office16/POWERPNT.EXE",
            "/pf86/Microsoft Office/root/Office16/POWERPNT.EXE",
            "/pf/Microsoft Office/Office14/POWERPNT.EXE",
        ] {
            assert!(ppt.contains(&PathBuf::from(path)), "{path}");
        }
        let c2r = ppt
            .iter()
            .position(|p| p.ends_with("root/Office16/POWERPNT.EXE"));
        let msi = ppt
            .iter()
            .position(|p| p.ends_with("Office12/POWERPNT.EXE"));
        assert!(c2r < msi, "newest versions are tried first");
        let unique: std::collections::HashSet<_> = ppt.iter().collect();
        assert_eq!(unique.len(), ppt.len(), "ProgramW6432 is not repeated");
        let vlc = candidate_paths("vlc.exe", "vlc", "VLC", None, &env);
        assert!(vlc.contains(&PathBuf::from("/pf/VideoLAN/VLC/vlc.exe")));
        let zoom = candidate_paths("zoom.exe", "zoom", "Zoom", None, &env);
        assert!(zoom.contains(&PathBuf::from("/roaming/Zoom/bin/zoom.exe")));
    }

    #[test]
    fn every_executable_name_is_located() {
        let root = scratch("second-name");
        let exe = root.join("MPC-HC").join("mpc-hc.exe");
        touch(&exe);
        let mut spec = AppSpec::from_entry(entry("mpc-hc").unwrap());
        let pf = root.to_string_lossy().into_owned();
        let env = |k: &str| (k == "ProgramFiles").then(|| pf.clone());
        assert_eq!(locate_spec(&spec, None, env), Some(exe));
        spec.windows.truncate(1);
        assert_eq!(locate_spec(&spec, None, env), None);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stage-info-apps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"exe").unwrap();
    }

    #[test]
    fn config_central_receipts_are_followed_and_checked() {
        let receipt = r#"{"schemaVersion":1,"directory":"versions/0.8.4-0123456789abcdef0123456789abcdef","executable":"pvm-v0.8.4/x.exe"}"#;
        assert_eq!(
            receipt_executable(receipt),
            Some(
                [
                    "versions",
                    "0.8.4-0123456789abcdef0123456789abcdef",
                    "pvm-v0.8.4",
                    "x.exe"
                ]
                .iter()
                .collect()
            )
        );
        for bad in [
            r#"{"schemaVersion":2,"directory":"versions/a","executable":"x.exe"}"#,
            r#"{"schemaVersion":1,"directory":"other/a","executable":"x.exe"}"#,
            r#"{"schemaVersion":1,"directory":"versions/a","executable":"../../x.exe"}"#,
            r#"{"schemaVersion":1,"directory":"versions/a","executable":"C:/x.exe"}"#,
            r#"{"schemaVersion":1,"directory":"versions/a"}"#,
            "not json",
        ] {
            assert_eq!(receipt_executable(bad), None, "{bad}");
        }

        let local = scratch("cc");
        let app = local.join("ConfigCentral/apps/beffroi/x-id");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("current.json"), format!("\u{feff}{receipt}")).unwrap();
        let exe = app.join("versions/0.8.4-0123456789abcdef0123456789abcdef/pvm-v0.8.4/x.exe");
        assert_eq!(
            locate_in("x.exe", "x-id", "X", None, |k: &str| (k == "LOCALAPPDATA")
                .then(|| local.display().to_string())),
            None,
            "receipt without the file"
        );
        touch(&exe);
        let env = |k: &str| (k == "LOCALAPPDATA").then(|| local.display().to_string());
        assert_eq!(locate_in("x.exe", "x-id", "X", None, env), Some(exe));
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[test]
    fn user_folders_are_searched_shallowly_newest_first() {
        let home = scratch("home");
        let old = home.join("Documents/tools/X.EXE");
        let new = home.join("Downloads/pvm-v0.9/pvm/x.exe");
        let deep = home.join("Downloads/a/b/c/d/x.exe");
        let hidden = home.join("Desktop/.cache/x.exe");
        for path in [&old, &deep, &hidden] {
            touch(path);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        touch(&new);
        let roots =
            user_folders(|k: &str| (k == "USERPROFILE").then(|| home.display().to_string()));
        assert_eq!(roots.len(), 3);
        assert_eq!(
            search_folders(&roots, "x.exe", 3, SEARCH_BUDGET),
            [new.clone(), old]
        );
        // The budget bounds the work; nothing is found when it runs out first.
        assert!(search_folders(&roots, "x.exe", 3, 1).is_empty());
        let env = |k: &str| (k == "USERPROFILE").then(|| home.display().to_string());
        assert_eq!(locate_in("x.exe", "x-id", "X", None, env), Some(new));
        // A copy beside Stage Info wins over everything else.
        let beside = home.join("bundle");
        touch(&beside.join("x.exe"));
        let env = |k: &str| (k == "USERPROFILE").then(|| home.display().to_string());
        assert_eq!(
            locate_in("x.exe", "x-id", "X", Some(&beside), env),
            Some(beside.join("x.exe"))
        );
        std::fs::remove_dir_all(&home).unwrap();
    }

    /// A fake process table recording every call.
    #[derive(Default)]
    struct Fake {
        running: RefCell<Vec<u32>>,
        installed: bool,
        closes: bool,
        start_fails: bool,
        log: RefCell<Vec<String>>,
    }

    impl Backend for Fake {
        fn pids(&self, _: &AppSpec) -> Vec<u32> {
            self.running.borrow().clone()
        }
        fn locate(&self, _: &AppSpec) -> Option<PathBuf> {
            self.installed.then(|| PathBuf::from("/apps/pvm.exe"))
        }
        fn start(&self, _: &Path) -> Result<(), String> {
            self.log.borrow_mut().push("start".into());
            if self.start_fails {
                return Err("denied".into());
            }
            self.running.borrow_mut().push(99);
            Ok(())
        }
        fn close(&self, pid: u32) -> Result<(), String> {
            self.log.borrow_mut().push(format!("close {pid}"));
            if self.closes {
                self.running.borrow_mut().retain(|p| *p != pid);
            }
            Ok(())
        }
        fn terminate(&self, pid: u32) -> Result<(), String> {
            self.log.borrow_mut().push(format!("terminate {pid}"));
            self.running.borrow_mut().retain(|p| *p != pid);
            Ok(())
        }
    }

    fn pvm() -> AppSpec {
        AppSpec::from_entry(entry(PPT_VIDEO_MONITOR).unwrap())
    }

    fn powerpoint() -> AppSpec {
        AppSpec::from_entry(entry("powerpoint").unwrap())
    }

    #[test]
    fn launch_starts_only_installed_launchable_entries_not_running() {
        let fake = Fake {
            installed: true,
            ..Fake::default()
        };
        let job = Job::launch(&pvm(), &fake);
        assert!(matches!(job.phase, Phase::Started(_)) && job.finished());
        assert!(job.message().contains("Started PowerPoint Video Monitor"));
        let again = Job::launch(&pvm(), &fake);
        assert!(again.message().contains("already running"));
        let missing = Job::launch(&pvm(), &Fake::default());
        assert!(missing.message().contains("was not found"));
        let protected = Job::launch(&powerpoint(), &fake);
        assert!(protected.message().contains("status only"));
        let failing = Fake {
            installed: true,
            start_fails: true,
            ..Fake::default()
        };
        assert!(Job::launch(&pvm(), &failing).message().contains("denied"));
    }

    #[test]
    fn relaunch_closes_gracefully_then_starts() {
        let fake = Fake {
            installed: true,
            closes: true,
            running: RefCell::new(vec![7]),
            ..Fake::default()
        };
        let now = Instant::now();
        let mut job = Job::relaunch(&pvm(), &fake, now);
        assert!(matches!(job.phase, Phase::Closing { .. }));
        job.tick(&fake, now);
        assert!(matches!(job.phase, Phase::Started(_)));
        assert_eq!(*fake.log.borrow(), ["close 7", "start"]);
    }

    #[test]
    fn relaunch_needs_a_second_confirmation_to_end_a_stuck_process() {
        let fake = Fake {
            installed: true,
            running: RefCell::new(vec![7]),
            ..Fake::default()
        };
        let now = Instant::now();
        let mut job = Job::relaunch(&pvm(), &fake, now);
        job.tick(&fake, now + Duration::from_secs(1));
        assert!(matches!(job.phase, Phase::Closing { .. }));
        job.tick(&fake, now + CLOSE_TIMEOUT);
        assert_eq!(job.phase, Phase::AskTerminate);
        assert!(job.message().contains("End it?"));
        assert!(!fake.log.borrow().iter().any(|l| l.starts_with("terminate")));
        job.terminate_confirmed(&fake);
        assert!(matches!(job.phase, Phase::Started(_)));
        assert_eq!(*fake.log.borrow(), ["close 7", "terminate 7", "start"]);

        let mut cancelled = Job::relaunch(&pvm(), &fake, now);
        cancelled.tick(&fake, now + CLOSE_TIMEOUT);
        cancelled.cancel();
        assert_eq!(cancelled.phase, Phase::Cancelled);
        assert!(cancelled.message().contains("cancelled"));
    }

    #[test]
    fn protected_entries_are_never_closed_or_ended() {
        let fake = Fake {
            installed: true,
            running: RefCell::new(vec![5]),
            ..Fake::default()
        };
        let mut job = Job::relaunch(&powerpoint(), &fake, Instant::now());
        assert!(matches!(job.phase, Phase::Failed(_)));
        job.phase = Phase::AskTerminate;
        job.terminate_confirmed(&fake);
        assert!(fake.log.borrow().is_empty());
        // Not running: relaunch simply starts.
        let idle = Fake {
            installed: true,
            ..Fake::default()
        };
        assert!(matches!(
            Job::relaunch(&pvm(), &idle, Instant::now()).phase,
            Phase::Started(_)
        ));
    }
}
