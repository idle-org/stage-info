//! "Start Stage Info when I sign in": one per-user startup entry, written
//! only when the user turns it on and removed when they turn it off.
//!
//! - Windows: value `Stage Info` under
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, the quoted
//!   executable path. Task Manager can disable it (`StartupApproved`); turning
//!   it on again clears that.
//! - Linux and BSD: `$XDG_CONFIG_HOME/autostart/stage-info.desktop`
//!   (`~/.config/autostart` by default), a Desktop Entry.
//! - macOS: `~/Library/LaunchAgents/com.beffroi.stage-info.plist`, a launch
//!   agent with `RunAtLoad`.
//!
//! No administrator rights are needed and nothing else is changed. The
//! entry starts the executable that turned it on; a portable copy that moves
//! must turn it on again (the status says so). The format is documented in
//! `docs/interfaces/desktop-launchers.md`.
use std::path::{Path, PathBuf};

/// Whether this build can add a startup entry.
pub const SUPPORTED: bool = cfg!(any(windows, unix));

/// Name of the Windows `Run` value.
pub const RUN_VALUE: &str = "Stage Info";
/// Windows per-user `Run` key, under `HKEY_CURRENT_USER`.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager records disabled `Run` entries.
pub const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// macOS launch agent label (also its file name).
pub const AGENT_LABEL: &str = "com.beffroi.stage-info";

/// The startup entry as found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// No entry: Stage Info does not start by itself.
    Off,
    /// The entry starts this copy of Stage Info.
    On,
    /// The entry exists but is switched off (Task Manager, `Hidden=true`,
    /// `Disabled`).
    Disabled,
    /// The entry starts something else, usually a copy that moved: what it runs.
    Elsewhere(String),
}

impl Status {
    /// One short sentence for the window.
    pub fn label(&self) -> String {
        match self {
            Self::Off => "Stage Info does not start by itself.".into(),
            Self::On => "Stage Info starts when you sign in.".into(),
            Self::Disabled => {
                "The startup entry is switched off (for example in Task Manager).".into()
            }
            Self::Elsewhere(command) => format!("The startup entry starts another copy: {command}"),
        }
    }
}

/// Windows `Run` value: the quoted executable.
pub fn run_command(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// A Desktop Entry `Exec` value: the path quoted with Desktop Entry escaping
/// (`"`, `` ` ``, `$`, `\` escaped; `%` doubled).
pub fn exec_value(exe: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in exe.display().to_string().chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// The Linux/BSD autostart file.
pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Stage Info\n\
         Comment=Network and display information for show computers\n\
         Exec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_value(exe)
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The macOS launch agent.
pub fn launch_agent(exe: &Path) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>Label</key>\n\t<string>{AGENT_LABEL}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<true/>\n\
         \t<key>ProcessType</key>\n\t<string>Interactive</string>\n\
         </dict>\n</plist>\n",
        xml_escape(&exe.display().to_string())
    )
}

/// Status of a Windows `Run` value (`None`: absent). `approved` is the
/// `StartupApproved` value, whose first byte is odd when Task Manager
/// disabled the entry.
pub fn windows_status(value: Option<&str>, approved: Option<&[u8]>, exe: &Path) -> Status {
    let Some(value) = value.map(str::trim) else {
        return Status::Off;
    };
    if !value.eq_ignore_ascii_case(&run_command(exe)) {
        return Status::Elsewhere(value.to_string());
    }
    if approved
        .and_then(|bytes| bytes.first())
        .is_some_and(|first| first & 1 == 1)
    {
        Status::Disabled
    } else {
        Status::On
    }
}

/// Status of a Linux/BSD autostart file (`None`: absent).
pub fn desktop_status(file: Option<&str>, exe: &Path) -> Status {
    let Some(file) = file else {
        return Status::Off;
    };
    let value = |key: &str| {
        file.lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix(key)?.trim_start().strip_prefix('='))
            .map(str::trim)
    };
    let exec = value("Exec").unwrap_or_default();
    if exec != exec_value(exe) {
        return Status::Elsewhere(exec.to_string());
    }
    let off = |key: &str, word: &str| value(key).is_some_and(|v| v.eq_ignore_ascii_case(word));
    if off("Hidden", "true") || off("X-GNOME-Autostart-enabled", "false") {
        Status::Disabled
    } else {
        Status::On
    }
}

/// Status of a macOS launch agent (`None`: absent).
pub fn agent_status(file: Option<&str>, exe: &Path) -> Status {
    let Some(file) = file else {
        return Status::Off;
    };
    let wanted = format!(
        "<string>{}</string>",
        xml_escape(&exe.display().to_string())
    );
    if !file.contains(&wanted) {
        let program = file
            .split("<string>")
            .skip(2)
            .find_map(|rest| rest.split("</string>").next())
            .unwrap_or("something else");
        return Status::Elsewhere(program.to_string());
    }
    let compact: String = file.split_whitespace().collect();
    if compact.contains("<key>Disabled</key><true/>") {
        Status::Disabled
    } else {
        Status::On
    }
}

/// Linux/BSD autostart file path from `XDG_CONFIG_HOME` or `HOME`.
pub fn desktop_entry_path(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let config = env("XDG_CONFIG_HOME")
        .filter(|dir| Path::new(dir).is_absolute())
        .map(PathBuf::from)
        .or_else(|| {
            env("HOME")
                .filter(|h| !h.is_empty())
                .map(|h| Path::new(&h).join(".config"))
        })?;
    Some(config.join("autostart").join("stage-info.desktop"))
}

/// macOS launch agent path from `HOME`.
pub fn launch_agent_path(env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let home = env("HOME").filter(|h| !h.is_empty())?;
    Some(
        Path::new(&home)
            .join("Library/LaunchAgents")
            .join(format!("{AGENT_LABEL}.plist")),
    )
}

/// The executable an entry for another copy starts ([`Status::Elsewhere`]):
/// the quoted part when quoted, with Desktop Entry escapes undone when
/// `desktop` (Linux/BSD), otherwise the whole command.
pub fn command_executable(command: &str, desktop: bool) -> PathBuf {
    let command = command.trim();
    let Some(rest) = command.strip_prefix('"') else {
        return PathBuf::from(command);
    };
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' if desktop => out.extend(chars.next()),
            '%' if desktop && chars.clone().next() == Some('%') => {
                chars.next();
                out.push('%');
            }
            _ => out.push(c),
        }
    }
    PathBuf::from(out)
}

/// The other copy the sign-in entry starts, if it starts one.
pub fn other_copy() -> Option<PathBuf> {
    match status().ok()? {
        Status::Elsewhere(command) => Some(command_executable(
            &command,
            cfg!(unix) && !cfg!(target_os = "macos"),
        )),
        _ => None,
    }
}

fn this_exe() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|e| format!("Stage Info could not find its own executable: {e}"))
}

/// Read the startup entry.
pub fn status() -> Result<Status, String> {
    let exe = this_exe()?;
    native::status(&exe)
}

/// Turn the entry on (or point it at this copy). Returns the new status.
pub fn enable() -> Result<Status, String> {
    let exe = this_exe()?;
    native::enable(&exe)?;
    native::status(&exe)
}

/// Remove the entry. Returns the new status.
pub fn disable() -> Result<Status, String> {
    let exe = this_exe()?;
    native::disable()?;
    native::status(&exe)
}

#[cfg(unix)]
mod native {
    use super::Status;
    use std::path::{Path, PathBuf};

    fn env(key: &str) -> Option<String> {
        std::env::var(key).ok()
    }

    fn entry() -> Result<PathBuf, String> {
        let path = if cfg!(target_os = "macos") {
            super::launch_agent_path(env)
        } else {
            super::desktop_entry_path(env)
        };
        path.ok_or_else(|| "HOME is not set, so there is no place for a startup entry".into())
    }

    fn read(path: &Path) -> Result<Option<String>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Could not read {}: {e}", path.display())),
        }
    }

    pub fn status(exe: &Path) -> Result<Status, String> {
        let file = read(&entry()?)?;
        Ok(if cfg!(target_os = "macos") {
            super::agent_status(file.as_deref(), exe)
        } else {
            super::desktop_status(file.as_deref(), exe)
        })
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        let path = entry()?;
        let text = if cfg!(target_os = "macos") {
            super::launch_agent(exe)
        } else {
            super::desktop_entry(exe)
        };
        let folder = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("Could not create {}: {e}", folder.display()))?;
        // Write beside, then rename, so a half-written entry is never used.
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, text)
            .and_then(|()| std::fs::rename(&temporary, &path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&temporary);
                format!("Could not write {}: {e}", path.display())
            })
    }

    pub fn disable() -> Result<(), String> {
        let path = entry()?;
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("Could not remove {}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod native {
    use super::{APPROVED_KEY, RUN_KEY, RUN_VALUE, Status};
    use std::path::Path;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW,
        RegGetValueW, RegSetKeyValueW,
    };
    use windows::core::PCWSTR;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// A value's bytes; `None` when it does not exist.
    fn get(key: &str, value: &str, string: bool) -> Option<Vec<u8>> {
        let (key, value) = (wide(key), wide(value));
        let mut buffer = vec![0u8; 4096];
        let mut size = buffer.len() as u32;
        // SAFETY: NUL-terminated names; `buffer` holds `size` bytes.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                if string {
                    RRF_RT_REG_SZ
                } else {
                    RRF_RT_REG_BINARY
                },
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        (result == ERROR_SUCCESS).then(|| {
            buffer.truncate(size as usize);
            buffer
        })
    }

    pub fn status(exe: &Path) -> Result<Status, String> {
        let command = get(RUN_KEY, RUN_VALUE, true).map(|bytes| {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .take_while(|u| *u != 0)
                .collect();
            String::from_utf16_lossy(&units)
        });
        let approved = get(APPROVED_KEY, RUN_VALUE, false);
        Ok(super::windows_status(
            command.as_deref(),
            approved.as_deref(),
            exe,
        ))
    }

    fn delete(key: &str) -> Result<(), String> {
        let (key_name, value) = (wide(key), wide(RUN_VALUE));
        // SAFETY: NUL-terminated names.
        let result = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key_name.as_ptr()),
                PCWSTR(value.as_ptr()),
            )
        };
        if result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!(
                "Windows did not remove the startup entry: {}",
                crate::platform::windows::win32_message(result.0)
            ))
        }
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
        let data = wide(&super::run_command(exe));
        // SAFETY: NUL-terminated names; `data` is a NUL-terminated UTF-16
        // string of the byte length given.
        let result = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        };
        if result != ERROR_SUCCESS {
            return Err(format!(
                "Windows did not save the startup entry: {}",
                crate::platform::windows::win32_message(result.0)
            ));
        }
        // Turning it on here also undoes "Disabled" in Task Manager.
        delete(APPROVED_KEY)
    }

    pub fn disable() -> Result<(), String> {
        delete(RUN_KEY)?;
        delete(APPROVED_KEY)
    }
}

#[cfg(not(any(windows, unix)))]
mod native {
    use super::Status;
    use std::path::Path;
    const UNSUPPORTED: &str = "Starting with the computer is not available on this system";
    pub fn status(_: &Path) -> Result<Status, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn enable(_: &Path) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
    pub fn disable() -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_string())
        }
    }

    #[test]
    fn windows_entries_are_recognised() {
        let exe = Path::new(r"C:\Show\Stage Info\stage-info.exe");
        assert_eq!(run_command(exe), r#""C:\Show\Stage Info\stage-info.exe""#);
        assert_eq!(windows_status(None, None, exe), Status::Off);
        let mine = run_command(exe);
        assert_eq!(windows_status(Some(&mine), None, exe), Status::On);
        assert_eq!(
            windows_status(Some(&mine.to_lowercase()), Some(&[2, 0, 0]), exe),
            Status::On
        );
        assert_eq!(
            windows_status(Some(&mine), Some(&[3, 0, 0]), exe),
            Status::Disabled
        );
        assert_eq!(
            windows_status(Some(r#""D:\old\stage-info.exe""#), None, exe),
            Status::Elsewhere(r#""D:\old\stage-info.exe""#.into())
        );
    }

    #[test]
    fn desktop_entries_escape_and_round_trip() {
        let exe = Path::new("/opt/show $1/100%/stage-info");
        assert_eq!(exec_value(exe), r#""/opt/show \$1/100%%/stage-info""#);
        let entry = desktop_entry(exe);
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
        assert_eq!(desktop_status(Some(&entry), exe), Status::On);
        assert_eq!(desktop_status(None, exe), Status::Off);
        let hidden = format!("{entry}Hidden=true\n");
        assert_eq!(desktop_status(Some(&hidden), exe), Status::Disabled);
        let off = entry.replace("enabled=true", "enabled=false");
        assert_eq!(desktop_status(Some(&off), exe), Status::Disabled);
        assert_eq!(
            desktop_status(Some(&entry), Path::new("/elsewhere/stage-info")),
            Status::Elsewhere(exec_value(exe))
        );
    }

    #[test]
    fn launch_agents_escape_and_round_trip() {
        let exe = Path::new("/Applications/A & B/stage-info");
        let agent = launch_agent(exe);
        assert!(agent.contains("<string>/Applications/A &amp; B/stage-info</string>"));
        assert!(agent.contains(&format!("<string>{AGENT_LABEL}</string>")));
        assert_eq!(agent_status(Some(&agent), exe), Status::On);
        assert_eq!(agent_status(None, exe), Status::Off);
        let disabled = agent.replace("</dict>", "<key>Disabled</key>\n<true/>\n</dict>");
        assert_eq!(agent_status(Some(&disabled), exe), Status::Disabled);
        assert_eq!(
            agent_status(Some(&agent), Path::new("/Other/stage-info")),
            Status::Elsewhere("/Applications/A &amp; B/stage-info".into())
        );
    }

    #[test]
    fn other_copies_executables_are_read_back() {
        for exe in [r"C:\Old Copy\stage-info.exe", "/opt/old $copy%/stage-info"] {
            let exe = Path::new(exe);
            assert_eq!(command_executable(&run_command(exe), false), exe);
            assert_eq!(command_executable(&exec_value(exe), true), exe);
        }
        assert_eq!(
            command_executable(" /Applications/Stage Info/stage-info ", false),
            Path::new("/Applications/Stage Info/stage-info")
        );
    }

    #[test]
    fn status_labels_say_what_runs() {
        assert!(Status::Elsewhere("x".into()).label().contains('x'));
        assert!(Status::On.label().contains("sign in"));
    }

    /// Unix paths: these files only exist on Unix-like systems.
    #[cfg(unix)]
    #[test]
    fn entry_paths_follow_the_conventions() {
        assert_eq!(
            desktop_entry_path(env(&[("HOME", "/home/crew")])),
            Some(PathBuf::from(
                "/home/crew/.config/autostart/stage-info.desktop"
            ))
        );
        assert_eq!(
            desktop_entry_path(env(&[("HOME", "/home/crew"), ("XDG_CONFIG_HOME", "/cfg")])),
            Some(PathBuf::from("/cfg/autostart/stage-info.desktop"))
        );
        // A relative XDG_CONFIG_HOME is invalid and ignored.
        assert_eq!(
            desktop_entry_path(env(&[("HOME", "/h"), ("XDG_CONFIG_HOME", "rel")])),
            Some(PathBuf::from("/h/.config/autostart/stage-info.desktop"))
        );
        assert_eq!(desktop_entry_path(env(&[])), None);
        assert_eq!(
            launch_agent_path(env(&[("HOME", "/Users/crew")])),
            Some(PathBuf::from(
                "/Users/crew/Library/LaunchAgents/com.beffroi.stage-info.plist"
            ))
        );
    }
}
