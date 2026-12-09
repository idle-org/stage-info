//! Read-only information model shared by every platform collector.
//!
//! Desktop pixels and active signal pixels must never be conflated, and a value a
//! platform does not report stays `None` rather than being inferred.
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// How an address was assigned, when the platform reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddressOrigin {
    Manual,
    Dhcp,
    /// Automatic link-local configuration such as 169.254.x.x or fe80::/10.
    LinkLocal,
    RouterAdvertisement,
    /// Also every value this version does not know.
    #[default]
    #[serde(other)]
    Other,
}

impl AddressOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Dhcp => "DHCP",
            Self::LinkLocal => "Self-assigned",
            Self::RouterAdvertisement => "Router advertisement",
            Self::Other => "Other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "AddressFields")]
pub struct Address {
    pub ip: IpAddr,
    prefix: u8,
    pub origin: Option<AddressOrigin>,
    /// The operating system detected another device using this address.
    pub conflict: bool,
}

/// Unvalidated wire form; [`Address`] deserializes through it so prefixes are checked.
#[derive(Deserialize)]
struct AddressFields {
    ip: IpAddr,
    prefix: u8,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    origin: Option<AddressOrigin>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    conflict: bool,
}

impl TryFrom<AddressFields> for Address {
    type Error = String;
    fn try_from(fields: AddressFields) -> Result<Self, String> {
        let mut address = Self::new(fields.ip, fields.prefix)?.with_origin(fields.origin);
        address.conflict = fields.conflict;
        Ok(address)
    }
}

impl Address {
    pub fn new(ip: impl Into<IpAddr>, prefix: u8) -> Result<Self, String> {
        let ip = ip.into();
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(format!("Prefix for {ip} must be between 0 and {max}"));
        }
        Ok(Self {
            ip,
            prefix,
            origin: None,
            conflict: false,
        })
    }

    #[must_use]
    pub fn with_origin(mut self, origin: Option<AddressOrigin>) -> Self {
        self.origin = origin;
        self
    }

    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Dotted mask followed by the prefix for IPv4; prefix only for IPv6.
    pub fn mask_label(&self) -> String {
        match self.ip {
            IpAddr::V4(_) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                format!("{} /{}", Ipv4Addr::from(mask), self.prefix)
            }
            IpAddr::V6(_) => format!("/{}", self.prefix),
        }
    }

    /// 169.254.0.0/16 or fe80::/10: usually means DHCP did not answer.
    pub fn is_link_local(&self) -> bool {
        match self.ip {
            IpAddr::V4(ip) => ip.is_link_local(),
            IpAddr::V6(ip) => ip.segments()[0] & 0xffc0 == 0xfe80,
        }
    }

    pub fn is_ipv4(&self) -> bool {
        self.ip.is_ipv4()
    }

    /// Origin wording; IPv6 link-local addresses are normal, not a DHCP failure.
    pub fn origin_label(&self) -> Option<&'static str> {
        self.origin.map(|origin| match origin {
            AddressOrigin::LinkLocal if !self.is_ipv4() => "Link-local",
            origin => origin.label(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Ethernet,
    WiFi,
    Cellular,
    /// VPN or other tunnel.
    Tunnel,
    /// Software adapter: virtual machines, containers, bridges, loopback-like.
    Virtual,
    /// Also every value this version does not know.
    #[default]
    #[serde(other)]
    Other,
}

impl AdapterKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ethernet => "Ethernet",
            Self::WiFi => "Wi-Fi",
            Self::Cellular => "Cellular",
            Self::Tunnel => "VPN / tunnel",
            Self::Virtual => "Virtual adapter",
            Self::Other => "Network adapter",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Up,
    Down,
    /// Also every value this version does not know.
    #[default]
    #[serde(other)]
    Unknown,
}

impl LinkState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "Connected",
            Self::Down => "Disconnected",
            Self::Unknown => "State unknown",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Network {
    /// Name the operating system shows to people, e.g. "Ethernet 2" or "eth0".
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub name: String,
    /// Hardware or driver description when it adds information.
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub kind: AdapterKind,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub state: LinkState,
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub mac: Option<String>,
    /// `Some(true)` when IPv4 DHCP is enabled; `None` when not reported.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub dhcp: Option<bool>,
    #[serde(default, deserialize_with = "crate::tolerant::list")]
    pub gateways: Vec<IpAddr>,
    #[serde(default, deserialize_with = "crate::tolerant::list")]
    pub dns: Vec<IpAddr>,
    /// Link speed in bits per second.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub speed_bps: Option<u64>,
    #[serde(default, deserialize_with = "crate::tolerant::list")]
    pub addresses: Vec<Address>,
    /// Operating-system interface index (Windows `IfIndex`): identifies the
    /// adapter in change requests together with its name. Protocol 2 minor 2.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub if_index: Option<u32>,
}

impl Network {
    /// Minimal adapter with unknown details, used by tests and simple collectors.
    pub fn new(name: impl Into<String>, kind: AdapterKind, state: LinkState) -> Self {
        Self {
            name: name.into(),
            description: None,
            kind,
            state,
            mac: None,
            dhcp: None,
            gateways: Vec::new(),
            dns: Vec::new(),
            speed_bps: None,
            addresses: Vec::new(),
            if_index: None,
        }
    }

    pub fn ipv4(&self) -> impl Iterator<Item = &Address> {
        self.addresses.iter().filter(|a| a.is_ipv4())
    }

    pub fn ipv6(&self) -> impl Iterator<Item = &Address> {
        self.addresses.iter().filter(|a| !a.is_ipv4())
    }

    /// Physical or unclassified adapters that are not known to be disconnected.
    /// Everything else (virtual, VPN, disconnected) is grouped in the details.
    pub fn is_prominent(&self) -> bool {
        self.state != LinkState::Down
            && matches!(
                self.kind,
                AdapterKind::Ethernet
                    | AdapterKind::WiFi
                    | AdapterKind::Cellular
                    | AdapterKind::Other
            )
    }

    /// An IPv4 address exists, but every one is self-assigned.
    pub fn only_self_assigned_ipv4(&self) -> bool {
        let mut any = false;
        for address in self.ipv4() {
            if !address.is_link_local() {
                return false;
            }
            any = true;
        }
        any
    }
}

/// Human-friendly link speed such as `1 Gbit/s` or `866.7 Mbit/s`.
pub fn speed_label(bps: u64) -> String {
    let (value, unit) = if bps >= 1_000_000_000 {
        (bps as f64 / 1e9, "Gbit/s")
    } else if bps >= 1_000_000 {
        (bps as f64 / 1e6, "Mbit/s")
    } else {
        (bps as f64 / 1e3, "kbit/s")
    };
    let text = format!("{value:.1}");
    format!("{} {unit}", text.strip_suffix(".0").unwrap_or(&text))
}

/// Upper-case colon-separated hardware address; `None` when empty or all zero.
pub fn mac_label(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.iter().all(|b| *b == 0) {
        return None;
    }
    Some(
        bytes
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pixels(pub u32, pub u32);

impl std::fmt::Display for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} × {}", self.0, self.1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RefreshRateFields")]
pub struct RefreshRate {
    numerator: u32,
    denominator: u32,
}

#[derive(Deserialize)]
struct RefreshRateFields {
    numerator: u32,
    denominator: u32,
}

impl TryFrom<RefreshRateFields> for RefreshRate {
    type Error = String;
    fn try_from(fields: RefreshRateFields) -> Result<Self, String> {
        Self::new(fields.numerator, fields.denominator)
    }
}

impl RefreshRate {
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, String> {
        if numerator == 0 || denominator == 0 {
            return Err("Refresh rate numerator and denominator must be non-zero".into());
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    pub fn label(self) -> String {
        if self.numerator.is_multiple_of(self.denominator) {
            format!("{} Hz", self.numerator / self.denominator)
        } else {
            format!(
                "{:.2} Hz",
                f64::from(self.numerator) / f64::from(self.denominator)
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanFormat {
    Progressive,
    InterlacedUpperFirst,
    InterlacedLowerFirst,
    Interlaced,
}

impl ScanFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Progressive => "Progressive",
            Self::InterlacedUpperFirst => "Interlaced · upper field first",
            Self::InterlacedLowerFirst => "Interlaced · lower field first",
            Self::Interlaced => "Interlaced",
        }
    }
}

/// Clockwise rotation applied between the desktop and the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rotation {
    None,
    Cw90,
    Cw180,
    Cw270,
}

impl Rotation {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Not rotated",
            Self::Cw90 => "Rotated 90°",
            Self::Cw180 => "Rotated 180°",
            Self::Cw270 => "Rotated 270°",
        }
    }

    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::Cw90 | Self::Cw270)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayKind {
    External,
    /// Laptop panel or other built-in screen.
    Internal,
    /// Remote desktop, indirect, wireless or other software output.
    Virtual,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub name: String,
    /// Connector such as HDMI or DisplayPort, when reported.
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub connector: Option<String>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub kind: Option<DisplayKind>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub primary: Option<bool>,
    /// Identifies the desktop this output shows; outputs sharing it are duplicated.
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub source: Option<String>,
    /// Desktop canvas size in physical pixels (before OS text scaling).
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub desktop: Option<Pixels>,
    /// Desktop position of the top-left corner.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub position: Option<(i32, i32)>,
    /// Active pixels of the signal leaving the computer.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub signal: Option<Pixels>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub refresh_rate: Option<RefreshRate>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub scan_format: Option<ScanFormat>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub rotation: Option<Rotation>,
    /// GPU scaling mode used when the desktop and signal differ.
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub gpu_scaling: Option<String>,
    /// OS text/app scaling in percent, e.g. 150.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub os_scale_percent: Option<u32>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub hdr: Option<bool>,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub bits_per_channel: Option<u32>,
    /// The size the screen itself asks for (its EDID preferred timing). Only
    /// a preference: never the signal actually sent.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub preferred: Option<Pixels>,
    /// Refresh rate of the EDID preferred timing.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub preferred_refresh_rate: Option<RefreshRate>,
}

impl Display {
    /// Desktop size expressed in the signal's orientation.
    fn desktop_in_signal_orientation(&self) -> Option<Pixels> {
        let desktop = self.desktop?;
        Some(if self.rotation.is_some_and(Rotation::swaps_axes) {
            Pixels(desktop.1, desktop.0)
        } else {
            desktop
        })
    }

    /// True only when both sizes are known and differ after accounting for rotation.
    pub fn differs(&self) -> bool {
        matches!(
            (self.desktop_in_signal_orientation(), self.signal),
            (Some(a), Some(b)) if a != b
        )
    }

    pub fn matches(&self) -> bool {
        matches!(
            (self.desktop_in_signal_orientation(), self.signal),
            (Some(a), Some(b)) if a == b
        )
    }

    /// Refresh rate and scan format as one readable value.
    pub fn timing_label(&self) -> Option<String> {
        let mut parts = Vec::with_capacity(2);
        if let Some(rate) = self.refresh_rate {
            parts.push(rate.label());
        }
        if let Some(format) = self.scan_format {
            parts.push(format.label().into());
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

/// Names of other displays that show the same desktop source.
pub fn duplicates_of<'a>(displays: &'a [Display], display: &Display) -> Vec<&'a str> {
    let Some(source) = &display.source else {
        return Vec::new();
    };
    displays
        .iter()
        .filter(|other| other.source.as_ref() == Some(source) && other.name != display.name)
        .map(|other| other.name.as_str())
        .collect()
}

/// What kind of show software a catalog application is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppCategory {
    Presentation,
    Playback,
    ShowControl,
    Streaming,
    StageTools,
    /// Also every value this version does not know.
    #[default]
    #[serde(other)]
    Other,
}

impl AppCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Presentation => "Presentation",
            Self::Playback => "Playback",
            Self::ShowControl => "Show control",
            Self::Streaming => "Streaming",
            Self::StageTools => "Stage tools",
            Self::Other => "Other",
        }
    }
}

/// Result of an application's own health check, when it has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppHealth {
    /// Running and answering its health check.
    Answering,
    /// Running, but its health check failed.
    NotAnswering,
}

/// A running application from the fixed show-application catalog.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunningApp {
    /// Stable catalog id, e.g. `powerpoint-video-monitor`.
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub id: String,
    /// Display name, e.g. `PowerPoint Video Monitor`.
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub name: String,
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub category: AppCategory,
    /// Running processes; 0 when unknown.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub instances: u32,
    /// `None` when the application has no health check (or it is unknown).
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub health: Option<AppHealth>,
    /// Short explanation of the health result, e.g. "not answering on :18080".
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub health_detail: Option<String>,
    /// What it has open (e.g. the presentation name). Only shared with other
    /// machines when the opt-in "share open file names" setting is on.
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub title: Option<String>,
}

impl RunningApp {
    /// Name to show; falls back to the id for incomplete received entries.
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    pub fn unhealthy(&self) -> bool {
        self.health == Some(AppHealth::NotAnswering)
    }
}

/// Where the computer's power comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    /// Mains power (also a laptop charging).
    Ac,
    Battery,
}

impl PowerSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ac => "Mains power",
            Self::Battery => "On battery",
        }
    }
}

/// Facts for a handover: what the computer runs and its state. Every value is
/// optional; unknown means unavailable here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemInfo {
    /// Operating system and version, e.g. `Windows 11 Pro 24H2 (build 26100.2605)`.
    #[serde(deserialize_with = "crate::tolerant::opt_text")]
    pub os_version: Option<String>,
    /// Seconds since the computer started.
    #[serde(deserialize_with = "crate::tolerant::value")]
    pub uptime_seconds: Option<u64>,
    #[serde(deserialize_with = "crate::tolerant::value")]
    pub power_source: Option<PowerSource>,
    /// Battery charge, 0–100; `None` without a battery.
    #[serde(deserialize_with = "crate::tolerant::value")]
    pub battery_percent: Option<u8>,
    /// Name of the default sound output, e.g. `Speakers (Realtek Audio)`.
    #[serde(deserialize_with = "crate::tolerant::opt_text")]
    pub audio_output: Option<String>,
}

impl SystemInfo {
    /// The power state as one line, e.g. `On battery · 64%`.
    pub fn power_label(&self) -> Option<String> {
        let battery = self
            .battery_percent
            .filter(|p| *p <= 100)
            .map(|p| format!("battery {p}%"));
        match (self.power_source, battery) {
            (Some(source), Some(battery)) => Some(format!("{} · {battery}", source.label())),
            (Some(source), None) => Some(source.label().to_string()),
            (None, Some(battery)) => Some(battery),
            (None, None) => None,
        }
    }
}

/// Uptime as `3 d 4 h`, `5 h 12 min` or `7 min`.
pub fn uptime_label(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min")
    }
}

/// An application another machine may ask this one to start or restart
/// (still with consent there).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchableApp {
    /// Catalog id or the target's own id, e.g. `custom-millumin`.
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub id: String,
    #[serde(default, deserialize_with = "crate::tolerant::text")]
    pub name: String,
}

/// A collected section, or a reason it is unavailable. Never an empty success.
pub type Section<T> = Result<T, String>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, deserialize_with = "crate::tolerant::opt_text")]
    pub computer: Option<String>,
    #[serde(
        default = "crate::tolerant::not_reported",
        with = "crate::tolerant::section"
    )]
    pub networks: Section<Vec<Network>>,
    #[serde(
        default = "crate::tolerant::not_reported",
        with = "crate::tolerant::section"
    )]
    pub displays: Section<Vec<Display>>,
    /// Running show applications from the catalog. Missing from machines
    /// older than protocol 2 minor 1.
    #[serde(
        default = "crate::tolerant::not_reported",
        with = "crate::tolerant::section"
    )]
    pub applications: Section<Vec<RunningApp>>,
    /// Platform limitations worth explaining that are not errors.
    #[serde(default, deserialize_with = "crate::tolerant::texts")]
    pub notes: Vec<String>,
    /// Applications other machines may ask to start here; empty unless the
    /// sender allows remote launches. Missing before protocol 2 minor 3.
    #[serde(default, deserialize_with = "crate::tolerant::list")]
    pub launchable: Vec<LaunchableApp>,
    /// OS version, uptime, power and sound output. Missing before protocol 2
    /// minor 3, or when nothing could be read.
    #[serde(default, deserialize_with = "crate::tolerant::value")]
    pub system: Option<SystemInfo>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            computer: None,
            networks: Ok(Vec::new()),
            displays: Ok(Vec::new()),
            applications: Ok(Vec::new()),
            notes: Vec::new(),
            launchable: Vec::new(),
            system: None,
        }
    }
}

impl Snapshot {
    pub fn networks(&self) -> &[Network] {
        self.networks.as_deref().unwrap_or(&[])
    }

    pub fn displays(&self) -> &[Display] {
        self.displays.as_deref().unwrap_or(&[])
    }

    pub fn applications(&self) -> &[RunningApp] {
        self.applications.as_deref().unwrap_or(&[])
    }

    /// The same snapshot without application titles (open file names), for
    /// sharing when the opt-in setting is off.
    #[must_use]
    pub fn without_app_titles(mut self) -> Self {
        if let Ok(apps) = &mut self.applications {
            for app in apps {
                app.title = None;
            }
        }
        self
    }
}

fn address(ip: impl Into<IpAddr>, prefix: u8, origin: AddressOrigin) -> Address {
    Address::new(ip, prefix)
        .expect("demo prefix is valid")
        .with_origin(Some(origin))
}

/// Clearly labelled example values using documentation address ranges.
pub fn demo() -> Snapshot {
    let documentation_v6 = Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, 0x10);
    Snapshot {
        computer: Some("EXAMPLE-PLAYBACK-1".into()),
        networks: Ok(vec![
            Network {
                name: "Ethernet — example show network".into(),
                description: Some("Example 1 GbE adapter".into()),
                kind: AdapterKind::Ethernet,
                state: LinkState::Up,
                mac: Some("00:00:5E:00:53:01".into()),
                dhcp: Some(false),
                gateways: vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))],
                dns: vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 53))],
                speed_bps: Some(1_000_000_000),
                if_index: Some(12),
                addresses: vec![
                    address(Ipv4Addr::new(192, 0, 2, 10), 24, AddressOrigin::Manual),
                    address(Ipv4Addr::new(198, 51, 100, 42), 24, AddressOrigin::Manual),
                    address(documentation_v6, 64, AddressOrigin::RouterAdvertisement),
                ],
            },
            Network {
                name: "Wi-Fi — example venue network".into(),
                description: Some("Example wireless adapter".into()),
                kind: AdapterKind::WiFi,
                state: LinkState::Up,
                mac: Some("00:00:5E:00:53:02".into()),
                dhcp: Some(true),
                gateways: vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1))],
                dns: vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 1))],
                speed_bps: Some(866_700_000),
                if_index: Some(18),
                addresses: vec![address(
                    Ipv4Addr::new(203, 0, 113, 27),
                    24,
                    AddressOrigin::Dhcp,
                )],
            },
            Network {
                name: "USB Ethernet — example adapter without DHCP answer".into(),
                description: None,
                kind: AdapterKind::Ethernet,
                state: LinkState::Up,
                mac: Some("00:00:5E:00:53:03".into()),
                dhcp: Some(true),
                gateways: vec![],
                dns: vec![],
                speed_bps: Some(100_000_000),
                if_index: Some(23),
                addresses: vec![address(
                    Ipv4Addr::new(169, 254, 20, 7),
                    16,
                    AddressOrigin::LinkLocal,
                )],
            },
            Network::new(
                "Ethernet 3 — example unplugged adapter",
                AdapterKind::Ethernet,
                LinkState::Down,
            ),
        ]),
        displays: Ok(vec![
            Display {
                name: "Display 1 — example projector".into(),
                connector: Some("HDMI".into()),
                kind: Some(DisplayKind::External),
                primary: Some(false),
                source: Some("DISPLAY2".into()),
                desktop: Some(Pixels(1920, 1080)),
                position: Some((1920, 0)),
                signal: Some(Pixels(3840, 2160)),
                refresh_rate: Some(RefreshRate::new(60_000, 1_001).expect("valid")),
                scan_format: Some(ScanFormat::Progressive),
                rotation: Some(Rotation::None),
                gpu_scaling: Some("Stretched".into()),
                os_scale_percent: Some(100),
                hdr: Some(false),
                bits_per_channel: Some(8),
                preferred: Some(Pixels(3840, 2160)),
                preferred_refresh_rate: Some(RefreshRate::new(60, 1).expect("valid")),
            },
            Display {
                name: "Display 2 — example confidence monitor".into(),
                connector: Some("DisplayPort".into()),
                kind: Some(DisplayKind::External),
                primary: Some(true),
                source: Some("DISPLAY1".into()),
                desktop: Some(Pixels(1920, 1080)),
                position: Some((0, 0)),
                signal: Some(Pixels(1920, 1080)),
                refresh_rate: Some(RefreshRate::new(50, 1).expect("valid")),
                scan_format: Some(ScanFormat::Progressive),
                rotation: Some(Rotation::None),
                gpu_scaling: None,
                os_scale_percent: Some(125),
                hdr: Some(false),
                bits_per_channel: Some(8),
                preferred: Some(Pixels(1920, 1080)),
                preferred_refresh_rate: Some(RefreshRate::new(60, 1).expect("valid")),
            },
            Display {
                name: "Display 3 — example duplicate of the confidence monitor".into(),
                connector: Some("HDMI".into()),
                kind: Some(DisplayKind::External),
                primary: Some(true),
                source: Some("DISPLAY1".into()),
                desktop: Some(Pixels(1920, 1080)),
                position: Some((0, 0)),
                signal: None,
                ..Display::default()
            },
        ]),
        applications: Ok(vec![
            RunningApp {
                id: "powerpoint".into(),
                name: "PowerPoint".into(),
                category: AppCategory::Presentation,
                instances: 1,
                ..RunningApp::default()
            },
            RunningApp {
                id: "powerpoint-video-monitor".into(),
                name: "PowerPoint Video Monitor".into(),
                category: AppCategory::StageTools,
                instances: 1,
                health: Some(AppHealth::Answering),
                health_detail: Some("answering on :18080".into()),
                title: Some("Example keynote.pptx".into()),
            },
            RunningApp {
                id: "mpc-hc".into(),
                name: "MPC-HC".into(),
                category: AppCategory::Playback,
                instances: 1,
                ..RunningApp::default()
            },
        ]),
        notes: vec![],
        launchable: vec![LaunchableApp {
            id: "powerpoint-video-monitor".into(),
            name: "PowerPoint Video Monitor".into(),
        }],
        system: Some(SystemInfo {
            os_version: Some("Windows 11 Pro 24H2 (build 26100.2605)".into()),
            uptime_seconds: Some(3 * 3_600 + 25 * 60),
            power_source: Some(PowerSource::Ac),
            battery_percent: None,
            audio_output: Some("Speakers (example USB audio)".into()),
        }),
    }
}
