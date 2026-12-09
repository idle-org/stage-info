//! Optional, executable-relative JSON preferences.
//!
//! The file is read at startup and written only when the user explicitly saves
//! something (the machine role, network sharing, or a manually added machine).
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const CURRENT_VERSION: u32 = 5;
/// Longest machine role, in characters.
pub const ROLE_MAX_CHARS: usize = 48;
/// Most manually added machines kept in the file.
pub const MANUAL_PEERS_MAX: usize = 64;
/// Most previous roles remembered for this computer.
pub const RECENT_ROLES_MAX: usize = 12;
/// Most entries in `applications`.
pub const APPS_MAX: usize = 64;
/// Longest application name, executable name or id, in characters.
pub const APP_TEXT_MAX: usize = 64;
/// Longest application location, in characters.
pub const APP_PATH_MAX: usize = 1024;
/// Common roles offered as one-click suggestions when editing the role.
pub const PRESET_ROLES: &[&str] = &[
    "PowerPoint Main",
    "PowerPoint Backup",
    "PC Video 1",
    "PC Video 2",
    "Playback Main",
    "Playback Backup",
    "Confidence Monitor",
    "Timer",
    "Show Control",
    "Graphics",
    "Stream",
    "Recording",
    "Audio",
    "Lighting",
];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    #[default]
    Overview,
    Network,
    Displays,
    Machines,
    /// OS version, uptime, power and sound output. Config version 4 and later.
    Computer,
}

fn default_true() -> bool {
    true
}

/// One entry of `applications`: settings for a catalog application (its id),
/// or an application the user adds (any other id, with `name` and `process`).
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AppSetting {
    /// Catalog id (e.g. `vlc`) or the user's own id (e.g. `custom-millumin`).
    pub id: String,
    /// Report it when running. `false` hides a catalog application.
    #[serde(default = "default_true")]
    pub monitor: bool,
    /// Offer to start and restart it. `None` keeps the catalog default
    /// (only PowerPoint Video Monitor); added applications default to off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<bool>,
    /// Accept other machines' requests to start or restart it without asking
    /// here (still only while it may be started and remote launch is on).
    /// Config version 5 and later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_accept: bool,
    /// Where its executable is; `None` means search the usual places.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Name to show. Added applications only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Executable or process name to look for, e.g. `Millumin.exe`. Added
    /// applications only; defaults to the file name of `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Kind of software (`presentation`, `playback`, `show_control`,
    /// `streaming`, `stage_tools`, `other`). Added applications only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<crate::model::AppCategory>,
}

/// Application ids: 1–32 lowercase ASCII letters, digits or `-`.
pub fn is_app_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// An id for an added application from its name: `custom-` and a slug, made
/// unique against `taken`.
pub fn custom_app_id(name: &str, taken: &[&str]) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(20).collect();
    let base = format!(
        "custom-{}",
        if slug.is_empty() {
            "app"
        } else {
            slug.trim_end_matches('-')
        }
    );
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id.as_str()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

impl AppSetting {
    /// Check one entry; `catalog` says whether its id is a catalog id.
    pub fn validate(&self, catalog: bool) -> Result<(), String> {
        let id = &self.id;
        if !is_app_id(id) {
            return Err(format!(
                "applications id {id:?} must be 1-32 lowercase letters, digits or -"
            ));
        }
        let text_ok = |t: &Option<String>, max: usize| {
            t.as_ref().is_none_or(|t| {
                !t.trim().is_empty() && t.chars().count() <= max && !t.chars().any(char::is_control)
            })
        };
        if !text_ok(&self.path, APP_PATH_MAX) {
            return Err(format!("applications {id}: invalid path"));
        }
        if catalog {
            if self.name.is_some() || self.process.is_some() || self.category.is_some() {
                return Err(format!(
                    "applications {id}: name, process and category are fixed for catalog applications"
                ));
            }
            return Ok(());
        }
        if self.name.as_ref().is_none_or(|n| n.trim().is_empty()) {
            return Err(format!(
                "applications {id}: an added application needs a name"
            ));
        }
        if !text_ok(&self.name, APP_TEXT_MAX) || !text_ok(&self.process, APP_TEXT_MAX) {
            return Err(format!(
                "applications {id}: name or process is too long or invalid"
            ));
        }
        if self.process_name().is_none() {
            return Err(format!(
                "applications {id}: an added application needs a process or a path"
            ));
        }
        Ok(())
    }

    /// Executable name to look for: `process`, else the file name of `path`.
    pub fn process_name(&self) -> Option<String> {
        if let Some(process) = self
            .process
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            return Some(process.to_string());
        }
        let path = self.path.as_deref()?.trim();
        let name = path.rsplit(['/', '\\']).next()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub start_tab: Tab,
    /// What this machine does in the show, e.g. "PowerPoint Main".
    #[serde(default)]
    pub role: String,
    /// Announce this machine and look for others on the local network.
    #[serde(default = "default_true")]
    pub sharing: bool,
    /// Addresses (`ip` or `ip:port`) checked directly in addition to discovery.
    #[serde(default)]
    pub manual_peers: Vec<String>,
    /// Roles previously saved on this computer, most recent first.
    #[serde(default)]
    pub recent_roles: Vec<String>,
    /// Let other machines ask (with consent here) to launch or relaunch
    /// PowerPoint Video Monitor. Windows only; off by default.
    #[serde(default)]
    pub allow_remote_launch: bool,
    /// Accept every such request without asking here, for all applications
    /// allowed to start. Config version 5 and later; off by default.
    #[serde(default)]
    pub auto_accept_remote_launch: bool,
    /// Share what show applications have open (e.g. the presentation name).
    #[serde(default)]
    pub share_app_titles: bool,
    /// Let other machines ask (with consent here) to change this computer's
    /// IPv4 settings. Windows only, needs Stage Info run as administrator.
    #[serde(default)]
    pub allow_remote_network_changes: bool,
    /// Which show applications to monitor, start, and where they are.
    #[serde(default)]
    pub applications: Vec<AppSetting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigV1 {
    #[allow(dead_code)]
    version: u32,
    #[serde(default)]
    start_tab: Tab,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            start_tab: Tab::Overview,
            role: String::new(),
            sharing: true,
            manual_peers: Vec::new(),
            recent_roles: Vec::new(),
            allow_remote_launch: false,
            auto_accept_remote_launch: false,
            share_app_titles: false,
            allow_remote_network_changes: false,
            applications: Vec::new(),
        }
    }
}

/// The `version` of a preferences text, when readable.
fn value_version(text: &str) -> Option<u64> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()?
        .get("version")?
        .as_u64()
}

/// Trim and bound a role; control characters are removed.
pub fn clean_role(role: &str) -> String {
    role.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(ROLE_MAX_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        // Check the version before interpreting any version-specific fields.
        let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|v| v < 5)
        {
            // v4 → v5 migration: the same fields, without automatic acceptance.
            if value.get("auto_accept_remote_launch").is_some() {
                return Err("auto_accept_remote_launch needs config version 5".into());
            }
            let entries = value
                .get("applications")
                .and_then(serde_json::Value::as_array);
            if entries
                .into_iter()
                .flatten()
                .any(|a| a.get("auto_accept").is_some())
            {
                return Err("applications auto_accept needs config version 5".into());
            }
        }
        let mut config = match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(1) => {
                // v1 → v2 migration: keep the start tab, new fields take defaults.
                let v1: ConfigV1 = serde_json::from_value(value).map_err(|e| e.to_string())?;
                if v1.start_tab == Tab::Machines {
                    return Err("start_tab \"machines\" needs config version 2".into());
                }
                Self {
                    start_tab: v1.start_tab,
                    ..Self::default()
                }
            }
            Some(2) => {
                // v2 → v3 migration: identical fields, without recent roles.
                if value.get("applications").is_some() {
                    return Err("applications needs config version 4".into());
                }
                for field in [
                    "recent_roles",
                    "allow_remote_launch",
                    "share_app_titles",
                    "allow_remote_network_changes",
                ] {
                    if value.get(field).is_some() {
                        return Err(format!("{field} needs config version 3"));
                    }
                }
                serde_json::from_value::<Self>(value).map_err(|e| e.to_string())?
            }
            Some(3) => {
                // v3 → v4 migration: the same fields, without applications.
                if value.get("applications").is_some() {
                    return Err("applications needs config version 4".into());
                }
                serde_json::from_value::<Self>(value).map_err(|e| e.to_string())?
            }
            Some(4 | 5) => serde_json::from_value::<Self>(value).map_err(|e| e.to_string())?,
            Some(version) => {
                return Err(format!(
                    "Unsupported config version {version}; expected 1 to {CURRENT_VERSION}"
                ));
            }
            None => return Err("Config needs an integer version field".into()),
        };
        if config.start_tab == Tab::Computer && value_version(text).is_some_and(|v| v < 4) {
            return Err("start_tab \"computer\" needs config version 4".into());
        }
        if config.role.chars().count() > ROLE_MAX_CHARS {
            return Err(format!("role is longer than {ROLE_MAX_CHARS} characters"));
        }
        if config.manual_peers.len() > MANUAL_PEERS_MAX {
            return Err(format!("more than {MANUAL_PEERS_MAX} manual_peers"));
        }
        for peer in &config.manual_peers {
            crate::discovery::parse_manual_address(peer)
                .map_err(|e| format!("manual_peers entry {peer:?}: {e}"))?;
        }
        if config.recent_roles.len() > RECENT_ROLES_MAX {
            return Err(format!("more than {RECENT_ROLES_MAX} recent_roles"));
        }
        for role in &config.recent_roles {
            if role.chars().count() > ROLE_MAX_CHARS {
                return Err(format!("recent_roles entry {role:?} is too long"));
            }
        }
        if config.applications.len() > APPS_MAX {
            return Err(format!("more than {APPS_MAX} applications"));
        }
        for (index, app) in config.applications.iter().enumerate() {
            app.validate(crate::platform::apps::entry(&app.id).is_some())?;
            if config.applications[..index].iter().any(|a| a.id == app.id) {
                return Err(format!("applications {} is listed twice", app.id));
            }
        }
        config.role = clean_role(&config.role);
        let recent = std::mem::take(&mut config.recent_roles);
        for role in recent.iter().rev() {
            config.remember_role(role);
        }
        config.version = CURRENT_VERSION;
        Ok(config)
    }

    /// Put a role first in the recent list (case-insensitive duplicates removed).
    pub fn remember_role(&mut self, role: &str) {
        let role = clean_role(role);
        if role.is_empty() {
            return;
        }
        self.forget_role(&role);
        self.recent_roles.insert(0, role);
        self.recent_roles.truncate(RECENT_ROLES_MAX);
    }

    /// Remove a role from the recent list, e.g. one saved with a typo.
    pub fn forget_role(&mut self, role: &str) {
        self.recent_roles
            .retain(|r| !r.eq_ignore_ascii_case(role.trim()));
    }

    /// Whether a request from another machine to start or restart this
    /// application is accepted without asking here: remote launch must be on,
    /// and the application allowed to start (checked by the caller).
    pub fn auto_accepts(&self, id: &str) -> bool {
        self.allow_remote_launch
            && (self.auto_accept_remote_launch
                || self
                    .applications
                    .iter()
                    .any(|a| a.id == id && a.auto_accept))
    }

    /// The settings entry for an application, created when missing.
    pub fn app_setting(&mut self, id: &str) -> &mut AppSetting {
        let index = match self.applications.iter().position(|a| a.id == id) {
            Some(index) => index,
            None => {
                self.applications.push(AppSetting {
                    id: id.to_string(),
                    monitor: true,
                    ..AppSetting::default()
                });
                self.applications.len() - 1
            }
        };
        &mut self.applications[index]
    }

    /// Drop catalog entries that only repeat the defaults.
    pub fn tidy_applications(&mut self) {
        self.applications.retain(|a| {
            crate::platform::apps::entry(&a.id).is_none()
                || !a.monitor
                || a.launch.is_some()
                || a.auto_accept
                || a.path.is_some()
        });
    }

    /// Missing implicit config uses defaults; an explicitly selected file must exist.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if !explicit && e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
        }
    }

    /// Write the whole file as the current version: a temporary file is renamed over the
    /// old one so a failed write never leaves half a file behind.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut config = self.clone();
        config.version = CURRENT_VERSION;
        let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())? + "\n";
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, path))
            .map_err(|e| {
                let _ = fs::remove_file(&temporary);
                format!("Cannot save {}: {e}", path.display())
            })
    }
}
