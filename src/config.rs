//! Optional, executable-relative JSON preferences.
//!
//! The file is read at startup and written only when the user explicitly saves
//! something (the machine role, network sharing, or a manually added machine).
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const CURRENT_VERSION: u32 = 3;
/// Longest machine role, in characters.
pub const ROLE_MAX_CHARS: usize = 48;
/// Most manually added machines kept in the file.
pub const MANUAL_PEERS_MAX: usize = 64;
/// Most previous roles remembered for this computer.
pub const RECENT_ROLES_MAX: usize = 12;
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
}

fn default_true() -> bool {
    true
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
    /// Share what show applications have open (e.g. the presentation name).
    #[serde(default)]
    pub share_app_titles: bool,
    /// Let other machines ask (with consent here) to change this computer's
    /// IPv4 settings. Windows only, needs Stage Info run as administrator.
    #[serde(default)]
    pub allow_remote_network_changes: bool,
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
            share_app_titles: false,
            allow_remote_network_changes: false,
        }
    }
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
            Some(3) => serde_json::from_value::<Self>(value).map_err(|e| e.to_string())?,
            Some(version) => {
                return Err(format!(
                    "Unsupported config version {version}; expected 1 to {CURRENT_VERSION}"
                ));
            }
            None => return Err("Config needs an integer version field".into()),
        };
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

    /// Missing implicit config uses defaults; an explicitly selected file must exist.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if !explicit && e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
        }
    }

    /// Write the whole file as version 2: a temporary file is renamed over the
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
