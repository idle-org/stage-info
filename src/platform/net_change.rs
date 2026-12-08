//! Remote IPv4 change with automatic rollback (Windows only).
//!
//! The target drives everything: it journals the previous settings beside the
//! executable before applying anything, keeps the change only when the
//! requester confirms over the **new** address within [`CONFIRM_WINDOW`], and
//! otherwise (no confirmation, link lost, Stage Info closing) restores the
//! journal. A journal found at start-up is restored before anything else.
//! Validation, plausibility, the journal and the state machine ([`Change`])
//! are pure and tested on every host with a fake [`NetBackend`].
use crate::model::{AdapterKind, LinkState, Network, Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Windows only, like Match desktop to signal.
pub const SUPPORTED: bool = cfg!(windows);
/// Capability offered while the setting is on and Stage Info runs elevated.
pub const CAPABILITY: &str = "ipv4-change";
/// How long the target waits for confirmation over the new address.
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(60);
/// Journal file name, beside the executable.
pub const JOURNAL_FILE: &str = "stage-info-network-rollback.json";
pub const JOURNAL_VERSION: u32 = 1;
const MAX_DNS: usize = 2;

/// Complete IPv4 settings of one adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ipv4Settings {
    /// Address (and DNS, when `dns` is empty) from DHCP.
    pub dhcp: bool,
    /// Static addresses with prefix lengths; ignored with DHCP.
    pub addresses: Vec<(Ipv4Addr, u8)>,
    /// Default gateway; `None` for none (or DHCP-provided).
    pub gateway: Option<Ipv4Addr>,
    /// Static DNS servers in order; empty means DHCP-provided (with DHCP) or none.
    pub dns: Vec<Ipv4Addr>,
}

impl Ipv4Settings {
    /// One line for dialogs and reports.
    pub fn label(&self) -> String {
        if self.dhcp {
            return "DHCP (automatic)".into();
        }
        let addresses: Vec<String> = self
            .addresses
            .iter()
            .map(|(ip, prefix)| format!("{ip}/{prefix}"))
            .collect();
        let mut text = if addresses.is_empty() {
            "no address".to_string()
        } else {
            addresses.join(", ")
        };
        if let Some(gateway) = self.gateway {
            text.push_str(&format!(", gateway {gateway}"));
        }
        if !self.dns.is_empty() {
            let dns: Vec<String> = self.dns.iter().map(ToString::to_string).collect();
            text.push_str(&format!(", DNS {}", dns.join(" ")));
        }
        text
    }

    /// The first address, which the requester confirms over.
    pub fn primary(&self) -> Option<Ipv4Addr> {
        (!self.dhcp)
            .then(|| self.addresses.first().map(|(ip, _)| *ip))
            .flatten()
    }
}

fn mask(prefix: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)
}

/// Dotted mask for a prefix, e.g. `255.255.255.0`.
pub fn mask_of(prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(mask(prefix))
}

/// Both addresses are in the same subnet of `prefix`.
pub fn same_subnet(a: Ipv4Addr, b: Ipv4Addr, prefix: u8) -> bool {
    u32::from(a) & mask(prefix) == u32::from(b) & mask(prefix)
}

/// Check static settings before sending (and again on the target).
pub fn validate(settings: &Ipv4Settings) -> Result<(), String> {
    if settings.dhcp {
        return if settings.addresses.is_empty() && settings.gateway.is_none() {
            Ok(())
        } else {
            Err("DHCP takes no address or gateway".into())
        };
    }
    let [(address, prefix)] = settings.addresses[..] else {
        return Err("Give exactly one address".into());
    };
    if !(8..=30).contains(&prefix) {
        return Err("The prefix must be between 8 and 30".into());
    }
    if address.is_loopback()
        || address.is_multicast()
        || address.is_unspecified()
        || address.is_broadcast()
        || address.is_link_local()
    {
        return Err(format!("{address} cannot be used as an adapter address"));
    }
    let host = u32::from(address) & !mask(prefix);
    if host == 0 {
        return Err(format!("{address} is the network address of /{prefix}"));
    }
    if host == !mask(prefix) {
        return Err(format!("{address} is the broadcast address of /{prefix}"));
    }
    if let Some(gateway) = settings.gateway {
        if gateway == address {
            return Err("The gateway must differ from the address".into());
        }
        if !same_subnet(gateway, address, prefix) {
            return Err(format!(
                "The gateway {gateway} is outside {address}/{prefix}"
            ));
        }
        let gateway_host = u32::from(gateway) & !mask(prefix);
        if gateway_host == 0 || gateway_host == !mask(prefix) {
            return Err(format!("{gateway} cannot be a gateway in /{prefix}"));
        }
    }
    if settings.dns.len() > MAX_DNS {
        return Err("At most two DNS servers".into());
    }
    if settings
        .dns
        .iter()
        .any(|d| d.is_unspecified() || d.is_broadcast() || d.is_multicast())
    {
        return Err("Invalid DNS server".into());
    }
    Ok(())
}

/// Read the dialog's text fields. `prefix` also accepts a dotted mask.
pub fn parse_form(
    dhcp: bool,
    address: &str,
    prefix: &str,
    gateway: &str,
    dns: &str,
) -> Result<Ipv4Settings, String> {
    if dhcp {
        return Ok(Ipv4Settings {
            dhcp: true,
            ..Ipv4Settings::default()
        });
    }
    let ip = |text: &str, what: &str| -> Result<Ipv4Addr, String> {
        text.trim()
            .parse::<Ipv4Addr>()
            .map_err(|_| format!("{what}: {:?} is not an IPv4 address", text.trim()))
    };
    let address = ip(address, "Address")?;
    let prefix_text = prefix.trim().trim_start_matches('/');
    let prefix = match prefix_text.parse::<u8>() {
        Ok(prefix) => prefix,
        Err(_) => {
            let mask = ip(prefix_text, "Prefix or mask")?;
            let bits = u32::from(mask);
            if bits.leading_ones() + bits.trailing_zeros() != 32 {
                return Err(format!("{mask} is not a valid mask"));
            }
            u8::try_from(bits.leading_ones()).unwrap_or(0)
        }
    };
    let gateway = (!gateway.trim().is_empty())
        .then(|| ip(gateway, "Gateway"))
        .transpose()?;
    let dns = dns
        .split([',', ' ', ';'])
        .filter(|d| !d.trim().is_empty())
        .map(|d| ip(d, "DNS"))
        .collect::<Result<Vec<_>, _>>()?;
    let settings = Ipv4Settings {
        dhcp: false,
        addresses: vec![(address, prefix)],
        gateway,
        dns,
    };
    validate(&settings)?;
    Ok(settings)
}

/// An adapter that may be changed: connected physical (or unclassified)
/// Ethernet/Wi-Fi with a stable index. Virtual, VPN and disconnected are refused.
pub fn eligible(network: &Network) -> bool {
    network.if_index.is_some()
        && network.state == LinkState::Up
        && matches!(
            network.kind,
            AdapterKind::Ethernet | AdapterKind::WiFi | AdapterKind::Other
        )
}

/// The adapter's current IPv4 settings, from a reading.
pub fn settings_of(network: &Network) -> Ipv4Settings {
    let dhcp = network.dhcp.unwrap_or(false);
    let v4 = |ip: &IpAddr| match ip {
        IpAddr::V4(v4) => Some(*v4),
        IpAddr::V6(_) => None,
    };
    Ipv4Settings {
        dhcp,
        addresses: if dhcp {
            Vec::new()
        } else {
            network
                .ipv4()
                .filter(|a| !a.is_link_local())
                .filter_map(|a| v4(&a.ip).map(|ip| (ip, a.prefix())))
                .collect()
        },
        gateway: if dhcp {
            None
        } else {
            network.gateways.iter().find_map(v4)
        },
        // With DHCP, DNS may be static or from DHCP; Windows does not say which
        // in this reading, so static DNS is kept only for static adapters.
        dns: if dhcp {
            Vec::new()
        } else {
            network.dns.iter().filter_map(v4).take(MAX_DNS).collect()
        },
    }
}

/// Things the operator must know (and tick) before sending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Warnings {
    /// The new address is already used: by which machine or adapter.
    pub in_use_by: Option<String>,
    /// This computer has no address in the new subnet.
    pub lose_contact: bool,
}

impl Warnings {
    pub fn any(&self) -> bool {
        self.in_use_by.is_some() || self.lose_contact
    }
}

/// Warnings for a change of `target_index` on a machine whose reading is
/// `target`, given other known machines and this computer's reading.
pub fn warnings(
    settings: &Ipv4Settings,
    target: &Snapshot,
    target_index: u32,
    machines: &[(String, Vec<IpAddr>)],
    local: &Snapshot,
) -> Warnings {
    let Some((address, prefix)) = settings.addresses.first().copied() else {
        return Warnings::default();
    };
    let ip = IpAddr::V4(address);
    let mut in_use_by = machines
        .iter()
        .find(|(_, ips)| ips.contains(&ip))
        .map(|(name, _)| name.clone());
    if in_use_by.is_none() {
        in_use_by = target
            .networks()
            .iter()
            .filter(|n| n.if_index != Some(target_index))
            .find(|n| n.addresses.iter().any(|a| a.ip == ip))
            .map(|n| format!("its adapter {}", n.name));
    }
    let lose_contact = !local.networks().iter().any(|n| {
        n.state == LinkState::Up
            && n.ipv4().any(|a| match a.ip {
                IpAddr::V4(mine) => mine != address && same_subnet(mine, address, prefix),
                IpAddr::V6(_) => false,
            })
    });
    Warnings {
        in_use_by,
        lose_contact,
    }
}

// --------------------------------------------------------------- journal

/// The previous settings, written before any change (see `docs/interfaces/`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub version: u32,
    pub if_index: u32,
    pub adapter: String,
    pub previous: Ipv4Settings,
    /// Seconds since the Unix epoch after which the change counts as unconfirmed.
    pub deadline_unix: u64,
}

pub fn journal_path(beside: &Path) -> PathBuf {
    beside.join(JOURNAL_FILE)
}

/// Atomic write: temporary file renamed over the journal.
pub fn save_journal(path: &Path, journal: &Journal) -> Result<(), String> {
    let text = serde_json::to_string_pretty(journal).map_err(|e| e.to_string())? + "\n";
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, text)
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|e| {
            let _ = fs::remove_file(&temporary);
            format!("Cannot write {}: {e}", path.display())
        })
}

/// `Ok(None)` when there is no journal.
pub fn load_journal(path: &Path) -> Result<Option<Journal>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{} is damaged: {e}", path.display()))?;
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(1) => serde_json::from_value(value)
            .map(Some)
            .map_err(|e| format!("{} is damaged: {e}", path.display())),
        Some(other) => Err(format!(
            "{} has unsupported version {other}; restore the settings by hand",
            path.display()
        )),
        None => Err(format!("{} has no version", path.display())),
    }
}

// --------------------------------------------------------------- target

/// Native network operations (Windows); faked in tests.
pub trait NetBackend {
    fn read(&self, if_index: u32) -> Result<Ipv4Settings, String>;
    fn apply(&self, if_index: u32, settings: &Ipv4Settings) -> Result<(), String>;
    fn link_up(&self, if_index: u32) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangePhase {
    /// Applied; kept only if confirmed before `until`.
    Confirming {
        until: Instant,
    },
    Kept,
    /// Restored to the journal, with the reason.
    RolledBack(String),
    /// Could not restore: the previous values must be entered by hand.
    RestoreFailed {
        reason: String,
        previous: String,
    },
    /// Nothing was changed.
    Refused(String),
}

/// One change on the target.
#[derive(Debug)]
pub struct Change {
    pub if_index: u32,
    pub adapter: String,
    pub new: Ipv4Settings,
    pub previous: Ipv4Settings,
    journal: PathBuf,
    pub phase: ChangePhase,
    confirmed: bool,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Change {
    /// Journal the previous settings, then apply. A failed apply is restored.
    pub fn begin(
        backend: &dyn NetBackend,
        journal: &Path,
        if_index: u32,
        adapter: &str,
        new: Ipv4Settings,
        now: Instant,
    ) -> Self {
        let mut change = Self {
            if_index,
            adapter: adapter.to_string(),
            previous: Ipv4Settings::default(),
            new,
            journal: journal.to_path_buf(),
            phase: ChangePhase::Refused(String::new()),
            confirmed: false,
        };
        if let Err(error) = validate(&change.new) {
            change.phase = ChangePhase::Refused(error);
            return change;
        }
        match backend.read(if_index) {
            Ok(previous) => change.previous = previous,
            Err(error) => {
                change.phase = ChangePhase::Refused(format!("Cannot read the adapter: {error}"));
                return change;
            }
        }
        let entry = Journal {
            version: JOURNAL_VERSION,
            if_index,
            adapter: adapter.to_string(),
            previous: change.previous.clone(),
            deadline_unix: unix_now() + CONFIRM_WINDOW.as_secs(),
        };
        if let Err(error) = save_journal(journal, &entry) {
            change.phase = ChangePhase::Refused(format!("Nothing changed: {error}"));
            return change;
        }
        match backend.apply(if_index, &change.new) {
            Ok(()) => {
                change.phase = ChangePhase::Confirming {
                    until: now + CONFIRM_WINDOW,
                };
            }
            Err(error) => change.rollback(backend, format!("Windows refused the change: {error}")),
        }
        change
    }

    /// The requester reached this machine over the new address.
    pub fn confirm(&mut self) {
        if matches!(self.phase, ChangePhase::Confirming { .. }) {
            self.confirmed = true;
        }
    }

    pub fn tick(&mut self, backend: &dyn NetBackend, now: Instant) {
        let ChangePhase::Confirming { until } = self.phase else {
            return;
        };
        if self.confirmed {
            let _ = fs::remove_file(&self.journal);
            self.phase = ChangePhase::Kept;
        } else if !backend.link_up(self.if_index) {
            self.rollback(backend, "the adapter lost its link".into());
        } else if now >= until {
            self.rollback(
                backend,
                "no confirmation arrived over the new address in time".into(),
            );
        }
    }

    /// Stage Info is closing or the operator cancelled: restore now.
    pub fn abort(&mut self, backend: &dyn NetBackend, reason: &str) {
        if matches!(self.phase, ChangePhase::Confirming { .. }) {
            self.rollback(backend, reason.into());
        }
    }

    fn rollback(&mut self, backend: &dyn NetBackend, reason: String) {
        self.phase = match backend.apply(self.if_index, &self.previous) {
            Ok(()) => {
                let _ = fs::remove_file(&self.journal);
                ChangePhase::RolledBack(reason)
            }
            Err(error) => ChangePhase::RestoreFailed {
                reason: format!("{reason}; restoring failed: {error}"),
                previous: self.previous.label(),
            },
        };
    }

    pub fn finished(&self) -> bool {
        !matches!(self.phase, ChangePhase::Confirming { .. })
    }

    pub fn seconds_left(&self, now: Instant) -> u64 {
        match self.phase {
            ChangePhase::Confirming { until } => until.saturating_duration_since(now).as_secs(),
            _ => 0,
        }
    }

    /// One line for the window and the requester.
    pub fn message(&self, now: Instant) -> String {
        let adapter = &self.adapter;
        match &self.phase {
            ChangePhase::Confirming { .. } => format!(
                "{adapter} changed to {}; waiting for confirmation over the new address ({} s)",
                self.new.label(),
                self.seconds_left(now)
            ),
            ChangePhase::Kept => format!("{adapter} kept {}", self.new.label()),
            ChangePhase::RolledBack(reason) => {
                format!("{adapter} restored to {} ({reason})", self.previous.label())
            }
            ChangePhase::RestoreFailed { reason, previous } => format!(
                "{adapter} could not be restored ({reason}). Enter the previous settings by hand: {previous}"
            ),
            ChangePhase::Refused(reason) => reason.clone(),
        }
    }
}

/// At start-up: an existing journal means a change was never confirmed (crash,
/// power loss, kill). Restore it before anything else. `None` when no journal.
pub fn restore_on_start(
    backend: &dyn NetBackend,
    journal: &Path,
) -> Option<Result<String, String>> {
    match load_journal(journal) {
        Ok(None) => None,
        Err(error) => Some(Err(error)),
        Ok(Some(entry)) => Some(match backend.apply(entry.if_index, &entry.previous) {
            Ok(()) => {
                let _ = fs::remove_file(journal);
                Ok(format!(
                    "An unconfirmed network change was undone: {} is back to {}.",
                    entry.adapter,
                    entry.previous.label()
                ))
            }
            Err(error) => Err(format!(
                "An unconfirmed network change could not be undone on {} ({error}). Previous settings: {}",
                entry.adapter,
                entry.previous.label()
            )),
        }),
    }
}

/// Stage Info runs with administrator rights (needed to change addresses).
pub fn elevated() -> bool {
    #[cfg(windows)]
    {
        native::elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The platform backend; `None` where changes are not supported.
pub fn backend() -> Option<Box<dyn NetBackend + Send>> {
    #[cfg(windows)]
    {
        Some(Box::new(native::Windows))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// `netsh` argument lists applying `settings` to interface `if_index`. Only
/// the exit status is used; its localized output is never parsed.
pub fn netsh_commands(if_index: u32, settings: &Ipv4Settings) -> Vec<Vec<String>> {
    let name = format!("name={if_index}");
    let base = |verb: &str, what: &str| -> Vec<String> {
        vec![
            "interface".into(),
            "ipv4".into(),
            verb.into(),
            what.into(),
            name.clone(),
        ]
    };
    let mut commands = Vec::new();
    if settings.dhcp {
        let mut address = base("set", "address");
        address.push("source=dhcp".into());
        commands.push(address);
    } else {
        for (index, (ip, prefix)) in settings.addresses.iter().enumerate() {
            let mut command = if index == 0 {
                let mut c = base("set", "address");
                c.push("source=static".into());
                c
            } else {
                base("add", "address")
            };
            command.push(format!("address={ip}"));
            command.push(format!("mask={}", mask_of(*prefix)));
            if index == 0 {
                command.push(match settings.gateway {
                    Some(gateway) => format!("gateway={gateway}"),
                    None => "gateway=none".into(),
                });
            }
            commands.push(command);
        }
    }
    if settings.dns.is_empty() {
        let mut dns = base("set", "dnsservers");
        dns.push(if settings.dhcp {
            "source=dhcp".into()
        } else {
            "source=static".into()
        });
        if !settings.dhcp {
            dns.push("address=none".into());
        }
        commands.push(dns);
    } else {
        for (index, server) in settings.dns.iter().enumerate() {
            let mut dns = if index == 0 {
                let mut c = base("set", "dnsservers");
                c.push("source=static".into());
                c.push(format!("address={server}"));
                c.push("register=primary".into());
                c
            } else {
                let mut c = base("add", "dnsservers");
                c.push(format!("address={server}"));
                c.push(format!("index={}", index + 1));
                c
            };
            dns.push("validate=no".into());
            commands.push(dns);
        }
    }
    commands
}

#[cfg(windows)]
mod native {
    use super::{Ipv4Settings, NetBackend, netsh_commands, settings_of};
    use std::os::windows::process::CommandExt;
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn elevated() -> bool {
        // SAFETY: the token handle is checked and closed; the output is plain data.
        unsafe {
            let mut token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let mut elevation = TOKEN_ELEVATION::default();
            let mut size = 0u32;
            let ok = GetTokenInformation(
                token,
                TokenElevation,
                Some(std::ptr::from_mut(&mut elevation).cast()),
                u32::try_from(std::mem::size_of::<TOKEN_ELEVATION>()).unwrap_or(0),
                &mut size,
            )
            .is_ok();
            let _ = CloseHandle(token);
            ok && elevation.TokenIsElevated != 0
        }
    }

    pub struct Windows;

    fn find(if_index: u32) -> Result<crate::model::Network, String> {
        crate::platform::collect()
            .networks?
            .into_iter()
            .find(|n| n.if_index == Some(if_index))
            .ok_or_else(|| format!("adapter {if_index} not found"))
    }

    impl NetBackend for Windows {
        fn read(&self, if_index: u32) -> Result<Ipv4Settings, String> {
            find(if_index).map(|n| settings_of(&n))
        }

        fn apply(&self, if_index: u32, settings: &Ipv4Settings) -> Result<(), String> {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            let netsh = std::path::Path::new(&root)
                .join("System32")
                .join("netsh.exe");
            for args in netsh_commands(if_index, settings) {
                let status = std::process::Command::new(&netsh)
                    .args(&args)
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .map_err(|e| format!("cannot run netsh: {e}"))?;
                if !status.success() {
                    return Err(format!(
                        "netsh {} failed (exit {})",
                        args[2..4].join(" "),
                        status.code().unwrap_or(-1)
                    ));
                }
            }
            Ok(())
        }

        fn link_up(&self, if_index: u32) -> bool {
            find(if_index).is_ok_and(|n| n.state == crate::model::LinkState::Up)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Address, demo};
    use std::cell::RefCell;

    fn statics(ip: [u8; 4], prefix: u8, gateway: Option<[u8; 4]>) -> Ipv4Settings {
        Ipv4Settings {
            dhcp: false,
            addresses: vec![(Ipv4Addr::from(ip), prefix)],
            gateway: gateway.map(Ipv4Addr::from),
            dns: vec![],
        }
    }

    #[test]
    fn validation_rejects_unusable_settings() {
        assert!(validate(&statics([10, 0, 0, 12], 24, Some([10, 0, 0, 1]))).is_ok());
        for (bad, why) in [
            (statics([10, 0, 0, 0], 24, None), "network"),
            (statics([10, 0, 0, 255], 24, None), "broadcast"),
            (statics([10, 0, 0, 12], 31, None), "between 8"),
            (statics([10, 0, 0, 12], 7, None), "between 8"),
            (statics([10, 0, 0, 12], 24, Some([10, 0, 1, 1])), "outside"),
            (statics([10, 0, 0, 12], 24, Some([10, 0, 0, 12])), "differ"),
            (
                statics([10, 0, 0, 12], 24, Some([10, 0, 0, 255])),
                "cannot be a gateway",
            ),
            (statics([127, 0, 0, 2], 8, None), "cannot be used"),
            (statics([169, 254, 1, 1], 16, None), "cannot be used"),
        ] {
            let error = validate(&bad).unwrap_err();
            assert!(error.contains(why), "{bad:?}: {error}");
        }
        let mut many_dns = statics([10, 0, 0, 12], 24, None);
        many_dns.dns = vec![Ipv4Addr::new(1, 1, 1, 1); 3];
        assert!(validate(&many_dns).is_err());
        many_dns.dns = vec![Ipv4Addr::UNSPECIFIED];
        assert!(validate(&many_dns).is_err());
        let mut two = statics([10, 0, 0, 12], 24, None);
        two.addresses.push((Ipv4Addr::new(10, 0, 0, 13), 24));
        assert!(validate(&two).is_err());
        let dhcp = Ipv4Settings {
            dhcp: true,
            ..Ipv4Settings::default()
        };
        assert!(validate(&dhcp).is_ok());
        let mut bad_dhcp = dhcp.clone();
        bad_dhcp.gateway = Some(Ipv4Addr::LOCALHOST);
        assert!(validate(&bad_dhcp).is_err());
    }

    #[test]
    fn form_accepts_prefixes_masks_and_dns_lists() {
        let parsed = parse_form(
            false,
            " 10.0.0.12 ",
            "/24",
            "10.0.0.1",
            "10.0.0.53, 1.1.1.1",
        )
        .unwrap();
        assert_eq!(parsed.addresses, [(Ipv4Addr::new(10, 0, 0, 12), 24)]);
        assert_eq!(parsed.dns.len(), 2);
        assert_eq!(
            parsed.label(),
            "10.0.0.12/24, gateway 10.0.0.1, DNS 10.0.0.53 1.1.1.1"
        );
        assert_eq!(
            parse_form(false, "10.0.0.12", "255.255.0.0", "", "")
                .unwrap()
                .addresses[0]
                .1,
            16
        );
        assert!(
            parse_form(false, "10.0.0.12", "255.0.255.0", "", "")
                .unwrap_err()
                .contains("not a valid mask")
        );
        assert!(
            parse_form(false, "nope", "24", "", "")
                .unwrap_err()
                .contains("Address")
        );
        assert!(
            parse_form(false, "10.0.0.12", "24", "x", "")
                .unwrap_err()
                .contains("Gateway")
        );
        assert!(parse_form(true, "", "", "", "").unwrap().dhcp);
        assert_eq!(
            parse_form(true, "", "", "", "").unwrap().label(),
            "DHCP (automatic)"
        );
        assert_eq!(mask_of(24), Ipv4Addr::new(255, 255, 255, 0));
    }

    #[test]
    fn plausibility_and_warnings() {
        let snapshot = demo();
        let networks = snapshot.networks();
        assert!(eligible(&networks[0]));
        assert!(!eligible(&networks[3]), "disconnected");
        let mut virtual_adapter = networks[0].clone();
        virtual_adapter.kind = AdapterKind::Virtual;
        assert!(!eligible(&virtual_adapter));
        let mut unindexed = networks[0].clone();
        unindexed.if_index = None;
        assert!(!eligible(&unindexed));

        let previous = settings_of(&networks[0]);
        assert_eq!(previous.addresses.len(), 2);
        assert_eq!(previous.gateway, Some(Ipv4Addr::new(192, 0, 2, 1)));
        assert!(settings_of(&networks[1]).dhcp);

        // Moving to the Wi-Fi subnet: this computer (the demo) has an address there.
        let to_wifi = statics([203, 0, 113, 50], 24, None);
        let w = warnings(&to_wifi, &snapshot, 12, &[], &snapshot);
        assert!(!w.any());
        // The address belongs to a known machine.
        let taken = statics([203, 0, 113, 99], 24, None);
        let machines = vec![(
            "PC Video 1".to_string(),
            vec!["203.0.113.99".parse().unwrap()],
        )];
        let w = warnings(&taken, &snapshot, 12, &machines, &snapshot);
        assert_eq!(w.in_use_by.as_deref(), Some("PC Video 1"));
        // The address is on another adapter of the target.
        let own = statics([203, 0, 113, 27], 24, None);
        let w = warnings(&own, &snapshot, 12, &[], &snapshot);
        assert!(w.in_use_by.unwrap().contains("Wi-Fi"));
        // No local address in 10.9.0.0/16: contact will be lost.
        let away = statics([10, 9, 0, 5], 16, None);
        assert!(warnings(&away, &snapshot, 12, &[], &snapshot).lose_contact);
        let dhcp = Ipv4Settings {
            dhcp: true,
            ..Ipv4Settings::default()
        };
        assert!(!warnings(&dhcp, &snapshot, 12, &[], &snapshot).any());
    }

    #[test]
    fn netsh_commands_cover_static_dhcp_and_dns() {
        let mut settings = statics([10, 0, 0, 12], 24, Some([10, 0, 0, 1]));
        settings.addresses.push((Ipv4Addr::new(10, 0, 1, 12), 24));
        settings.dns = vec![Ipv4Addr::new(10, 0, 0, 53), Ipv4Addr::new(1, 1, 1, 1)];
        let commands = netsh_commands(12, &settings);
        assert_eq!(
            commands[0],
            [
                "interface",
                "ipv4",
                "set",
                "address",
                "name=12",
                "source=static",
                "address=10.0.0.12",
                "mask=255.255.255.0",
                "gateway=10.0.0.1"
            ]
        );
        assert_eq!(commands[1][2..4], ["add", "address"]);
        assert!(commands[2].iter().any(|a| a == "register=primary"));
        assert!(commands[3].iter().any(|a| a == "index=2"));
        let dhcp = netsh_commands(
            7,
            &Ipv4Settings {
                dhcp: true,
                ..Ipv4Settings::default()
            },
        );
        assert_eq!(dhcp.len(), 2);
        assert!(dhcp.iter().all(|c| c.iter().any(|a| a == "source=dhcp")));
        let bare = netsh_commands(7, &statics([10, 0, 0, 12], 24, None));
        assert!(bare[0].iter().any(|a| a == "gateway=none"));
        assert!(bare[1].iter().any(|a| a == "address=none"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stage-info-net-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        journal_path(&dir)
    }

    #[test]
    fn journal_round_trips_and_rejects_bad_files() {
        let path = scratch("journal");
        assert_eq!(load_journal(&path), Ok(None));
        let journal = Journal {
            version: JOURNAL_VERSION,
            if_index: 12,
            adapter: "Ethernet".into(),
            previous: statics([192, 0, 2, 10], 24, Some([192, 0, 2, 1])),
            deadline_unix: 1_800_000_000,
        };
        save_journal(&path, &journal).unwrap();
        assert_eq!(load_journal(&path), Ok(Some(journal)));
        let example = include_str!(
            "../../../../docs/interfaces/examples/stage-info-network-rollback-v1.json"
        );
        fs::write(&path, example).unwrap();
        assert_eq!(load_journal(&path).unwrap().unwrap().adapter, "Ethernet");
        fs::write(&path, r#"{"version":2}"#).unwrap();
        assert!(
            load_journal(&path)
                .unwrap_err()
                .contains("unsupported version 2")
        );
        fs::write(&path, "{").unwrap();
        assert!(load_journal(&path).unwrap_err().contains("damaged"));
        fs::write(&path, r#"{"version":1,"if_index":1}"#).unwrap();
        assert!(load_journal(&path).unwrap_err().contains("damaged"));
        fs::write(&path, r#"{}"#).unwrap();
        assert!(load_journal(&path).unwrap_err().contains("no version"));
        assert!(save_journal(Path::new("/nonexistent-dir/x.json"), &load_example()).is_err());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    fn load_example() -> Journal {
        serde_json::from_str(include_str!(
            "../../../../docs/interfaces/examples/stage-info-network-rollback-v1.json"
        ))
        .unwrap()
    }

    #[derive(Default)]
    struct Fake {
        current: RefCell<Ipv4Settings>,
        link: RefCell<bool>,
        fail_apply: RefCell<Vec<bool>>,
        applied: RefCell<Vec<Ipv4Settings>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                current: RefCell::new(statics([192, 0, 2, 10], 24, Some([192, 0, 2, 1]))),
                link: RefCell::new(true),
                ..Self::default()
            }
        }
    }

    impl NetBackend for Fake {
        fn read(&self, _: u32) -> Result<Ipv4Settings, String> {
            Ok(self.current.borrow().clone())
        }
        fn apply(&self, _: u32, settings: &Ipv4Settings) -> Result<(), String> {
            if self.fail_apply.borrow_mut().pop() == Some(true) {
                return Err("access denied".into());
            }
            self.applied.borrow_mut().push(settings.clone());
            *self.current.borrow_mut() = settings.clone();
            Ok(())
        }
        fn link_up(&self, _: u32) -> bool {
            *self.link.borrow()
        }
    }

    fn new_settings() -> Ipv4Settings {
        statics([10, 0, 0, 12], 24, Some([10, 0, 0, 1]))
    }

    #[test]
    fn confirmed_change_is_kept_and_the_journal_deleted() {
        let path = scratch("keep");
        let fake = Fake::new();
        let now = Instant::now();
        let mut change = Change::begin(&fake, &path, 12, "Ethernet", new_settings(), now);
        assert!(matches!(change.phase, ChangePhase::Confirming { .. }));
        assert!(path.exists(), "journal written before applying");
        assert_eq!(
            load_journal(&path).unwrap().unwrap().previous,
            change.previous
        );
        assert!(change.message(now).contains("waiting for confirmation"));
        assert_eq!(change.seconds_left(now), 60);
        change.confirm();
        change.tick(&fake, now);
        assert_eq!(change.phase, ChangePhase::Kept);
        assert!(!path.exists());
        assert!(change.finished() && change.message(now).contains("kept 10.0.0.12/24"));
        assert_eq!(*fake.current.borrow(), new_settings());
    }

    #[test]
    fn unconfirmed_link_lost_and_closing_restore_the_journal() {
        for case in ["timeout", "link", "close"] {
            let path = scratch(case);
            let fake = Fake::new();
            let before = fake.current.borrow().clone();
            let now = Instant::now();
            let mut change = Change::begin(&fake, &path, 12, "Ethernet", new_settings(), now);
            match case {
                "timeout" => {
                    change.tick(&fake, now + Duration::from_secs(30));
                    assert!(!change.finished());
                    change.tick(&fake, now + CONFIRM_WINDOW);
                }
                "link" => {
                    *fake.link.borrow_mut() = false;
                    change.tick(&fake, now);
                }
                _ => change.abort(&fake, "Stage Info closed"),
            }
            assert!(matches!(change.phase, ChangePhase::RolledBack(_)), "{case}");
            assert_eq!(*fake.current.borrow(), before, "{case}");
            assert!(!path.exists(), "{case}");
            assert!(change.message(now).contains("restored to 192.0.2.10/24"));
            change.confirm();
            change.tick(&fake, now);
            assert!(
                matches!(change.phase, ChangePhase::RolledBack(_)),
                "late confirm ignored"
            );
        }
    }

    #[test]
    fn failures_are_reported_and_a_failed_restore_keeps_the_journal() {
        let path = scratch("fail");
        let now = Instant::now();
        // Windows refuses the change: restored at once.
        let fake = Fake::new();
        *fake.fail_apply.borrow_mut() = vec![true];
        let change = Change::begin(&fake, &path, 12, "Ethernet", new_settings(), now);
        assert!(matches!(&change.phase, ChangePhase::RolledBack(r) if r.contains("access denied")));
        // The change works but restoring fails: journal kept, values written out.
        let fake = Fake::new();
        *fake.fail_apply.borrow_mut() = vec![true, false];
        let mut change = Change::begin(&fake, &path, 12, "Ethernet", new_settings(), now);
        change.tick(&fake, now + CONFIRM_WINDOW);
        assert!(matches!(change.phase, ChangePhase::RestoreFailed { .. }));
        assert!(
            change
                .message(now)
                .contains("by hand: 192.0.2.10/24, gateway 192.0.2.1")
        );
        assert!(path.exists());
        // Next start restores it.
        let fresh = Fake::new();
        *fresh.current.borrow_mut() = new_settings();
        let restored = restore_on_start(&fresh, &path).unwrap().unwrap();
        assert!(restored.contains("back to 192.0.2.10/24"));
        assert!(!path.exists());
        assert_eq!(restore_on_start(&fresh, &path), None);
        // Invalid requests change nothing.
        let fake = Fake::new();
        let bad = Change::begin(
            &fake,
            &path,
            12,
            "Ethernet",
            statics([10, 0, 0, 0], 24, None),
            now,
        );
        assert!(matches!(bad.phase, ChangePhase::Refused(_)) && fake.applied.borrow().is_empty());
        // Journal cannot be written: nothing applied.
        let fake = Fake::new();
        let nowhere = Path::new("/nonexistent-dir/j.json");
        let refused = Change::begin(&fake, nowhere, 12, "Ethernet", new_settings(), now);
        assert!(refused.message(now).starts_with("Nothing changed"));
        assert!(fake.applied.borrow().is_empty());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn restore_on_start_reports_unreadable_and_failing_journals() {
        let path = scratch("start");
        fs::write(&path, "{").unwrap();
        assert!(restore_on_start(&Fake::new(), &path).unwrap().is_err());
        save_journal(&path, &load_example()).unwrap();
        let failing = Fake::new();
        *failing.fail_apply.borrow_mut() = vec![true];
        let error = restore_on_start(&failing, &path).unwrap().unwrap_err();
        assert!(error.contains("Previous settings"));
        assert!(path.exists());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
        let _ = Address::new(Ipv4Addr::LOCALHOST, 8);
        assert!(!elevated() || cfg!(windows));
    }
}
