//! Optional, executable-relative JSON preferences. No automatic writes.
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    #[default]
    Overview,
    Network,
    Displays,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub start_tab: Tab,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            start_tab: Tab::Overview,
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        // Check the version before interpreting any version-specific fields.
        let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(1) => serde_json::from_value(value).map_err(|e| e.to_string()),
            Some(version) => Err(format!("Unsupported config version {version}; expected 1")),
            None => Err("Config needs an integer version field".into()),
        }
    }

    /// Missing implicit config uses defaults; an explicitly selected file must exist.
    pub fn load(path: &Path, explicit: bool) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if !explicit && e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
        }
    }
}
