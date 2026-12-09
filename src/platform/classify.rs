//! Pure classification and translation rules, compiled and tested on every host.
//!
//! Native collectors copy raw OS values into the plain records below; the rules
//! that turn them into the shared model live here so they can be exercised with
//! recorded fixtures without the native API.
#![cfg_attr(not(windows), allow(dead_code))]
use crate::model::{
    AdapterKind, Address, AddressOrigin, Display, DisplayKind, LinkState, Network, Pixels,
    PowerSource, RefreshRate, Rotation, ScanFormat, mac_label,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Best-effort kind for Unix interface names when no richer source exists.
pub fn kind_from_name(name: &str) -> AdapterKind {
    let lower = name.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| lower.starts_with(p));
    if starts(&[
        "tun",
        "tap",
        "utun",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zt",
        "gif",
        "stf",
    ]) {
        AdapterKind::Tunnel
    } else if starts(&[
        "docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "bridge", "awdl", "llw", "anpi",
        "ap1", "lxc", "lxd", "cni", "flannel", "podman", "vnet", "dummy", "ham",
    ]) {
        AdapterKind::Virtual
    } else if starts(&["wl", "wlan", "wifi", "ath", "iwn", "iwm"]) {
        AdapterKind::WiFi
    } else if starts(&["wwan", "rmnet", "pdp_ip"]) {
        AdapterKind::Cellular
    } else if starts(&[
        "eth", "enp", "eno", "ens", "enx", "em", "igb", "ix", "re", "bge",
    ]) {
        AdapterKind::Ethernet
    } else {
        AdapterKind::Other
    }
}

/// Connector label and kind from DRM/RandR/Wayland output names such as `HDMI-A-1`.
pub fn connector_from_output_name(name: &str) -> (Option<&'static str>, Option<DisplayKind>) {
    use DisplayKind::{External, Internal, Virtual};
    let upper = name.to_ascii_uppercase();
    let starts = |prefix: &str| upper.starts_with(prefix);
    let (label, kind) = if starts("EDP") || starts("LVDS") || starts("DSI") {
        ("Built-in", Internal)
    } else if starts("HDMI") {
        ("HDMI", External)
    } else if starts("DP") || starts("DISPLAYPORT") {
        ("DisplayPort", External)
    } else if starts("DVI") {
        ("DVI", External)
    } else if starts("VGA") {
        ("VGA", External)
    } else if starts("USB") || starts("DVI-I") {
        ("USB / indirect display", External)
    } else if starts("VIRTUAL") || starts("WRITEBACK") || starts("XWAYLAND") {
        ("Virtual output", Virtual)
    } else {
        return (None, None);
    };
    (Some(label), Some(kind))
}

/// Default IPv4 gateways per interface from `/proc/net/route`.
pub fn parse_proc_route(text: &str) -> Vec<(String, IpAddr)> {
    const RTF_GATEWAY: u32 = 0x2;
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (interface, destination, gateway, flags) = (
                fields.first()?,
                fields.get(1)?,
                fields.get(2)?,
                fields.get(3)?,
            );
            let flags = u32::from_str_radix(flags, 16).ok()?;
            let gateway = u32::from_str_radix(gateway, 16).ok()?;
            (*destination == "00000000" && flags & RTF_GATEWAY != 0 && gateway != 0).then(|| {
                // The kernel prints the address in host byte order (little-endian).
                let ip = Ipv4Addr::from(gateway.to_le_bytes());
                ((*interface).to_string(), IpAddr::V4(ip))
            })
        })
        .collect()
}

/// Default IPv6 gateways per interface from `/proc/net/ipv6_route`.
pub fn parse_proc_ipv6_route(text: &str) -> Vec<(String, IpAddr)> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (destination, prefix, next_hop, interface) = (
                fields.first()?,
                fields.get(1)?,
                fields.get(4)?,
                fields.get(9)?,
            );
            let next_hop = u128::from_str_radix(next_hop, 16).ok()?;
            (destination.bytes().all(|b| b == b'0') && *prefix == "00" && next_hop != 0).then(
                || {
                    (
                        (*interface).to_string(),
                        IpAddr::V6(Ipv6Addr::from(next_hop)),
                    )
                },
            )
        })
        .collect()
}

// ---------------------------------------------------------------- Windows network

pub const AF_INET: u16 = 2;
pub const AF_INET6: u16 = 23;

/// Parse a Windows `SOCKADDR_IN`/`SOCKADDR_IN6` copied as bytes.
pub fn parse_sockaddr(bytes: &[u8]) -> Option<IpAddr> {
    let family = u16::from_le_bytes(bytes.get(0..2)?.try_into().ok()?);
    match family {
        AF_INET => {
            let octets: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
            Some(IpAddr::V4(Ipv4Addr::from(octets)))
        }
        AF_INET6 => {
            let octets: [u8; 16] = bytes.get(8..24)?.try_into().ok()?;
            Some(IpAddr::V6(Ipv6Addr::from(octets)))
        }
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct RawUnicast {
    pub sockaddr: Vec<u8>,
    pub prefix_length: u8,
    pub prefix_origin: i32,
    pub suffix_origin: i32,
    pub dad_state: i32,
}

/// Values copied from one `IP_ADAPTER_ADDRESSES_LH` entry.
#[derive(Clone, Debug, Default)]
pub struct RawAdapter {
    pub friendly_name: String,
    pub description: String,
    pub if_type: u32,
    pub oper_status: i32,
    /// `HardwareInterface` from `GetIfEntry2`, when the call succeeded.
    pub hardware: Option<bool>,
    pub mac: Vec<u8>,
    pub dhcp_enabled: bool,
    pub unicast: Vec<RawUnicast>,
    pub gateways: Vec<Vec<u8>>,
    pub dns: Vec<Vec<u8>>,
    pub transmit_speed: u64,
    pub if_index: u32,
}

const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_PROP_VIRTUAL: u32 = 53;
const IF_TYPE_IEEE80211: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;
const IF_TYPE_WWANPP: u32 = 243;
const IF_TYPE_WWANPP2: u32 = 244;
const IF_OPER_STATUS_UP: i32 = 1;
const IF_OPER_STATUS_DOWN: i32 = 2;
const IF_OPER_STATUS_NOT_PRESENT: i32 = 6;
const IF_OPER_STATUS_LOWER_LAYER_DOWN: i32 = 7;
const PREFIX_ORIGIN_MANUAL: i32 = 1;
const PREFIX_ORIGIN_DHCP: i32 = 3;
const PREFIX_ORIGIN_ROUTER_ADVERTISEMENT: i32 = 4;
const DAD_INVALID: i32 = 0;
const DAD_DUPLICATE: i32 = 2;
const DAD_DEPRECATED: i32 = 3;

fn is_vpn_description(description: &str) -> bool {
    let lower = description.to_ascii_lowercase();
    [
        "vpn",
        "tap-windows",
        "tap-",
        "wireguard",
        "wintun",
        "tailscale",
        "zerotier",
        "openvpn",
        "fortinet",
        "anyconnect",
        "globalprotect",
        "pangp",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn windows_kind(raw: &RawAdapter) -> AdapterKind {
    if is_vpn_description(&raw.description) {
        return AdapterKind::Tunnel;
    }
    let by_type = match raw.if_type {
        IF_TYPE_ETHERNET_CSMACD => AdapterKind::Ethernet,
        IF_TYPE_IEEE80211 => AdapterKind::WiFi,
        IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => AdapterKind::Cellular,
        IF_TYPE_TUNNEL | IF_TYPE_PPP => AdapterKind::Tunnel,
        IF_TYPE_PROP_VIRTUAL => AdapterKind::Virtual,
        _ => AdapterKind::Other,
    };
    // Hyper-V, VirtualBox, VMware and Wi-Fi Direct adapters report Ethernet or
    // Wi-Fi types; the interface table says they are not hardware.
    if raw.hardware == Some(false) && by_type != AdapterKind::Tunnel {
        AdapterKind::Virtual
    } else {
        by_type
    }
}

fn windows_state(oper_status: i32) -> LinkState {
    match oper_status {
        IF_OPER_STATUS_UP => LinkState::Up,
        IF_OPER_STATUS_DOWN | IF_OPER_STATUS_NOT_PRESENT | IF_OPER_STATUS_LOWER_LAYER_DOWN => {
            LinkState::Down
        }
        _ => LinkState::Unknown,
    }
}

fn windows_origin(address: &Address, prefix_origin: i32) -> AddressOrigin {
    if address.is_link_local() {
        return AddressOrigin::LinkLocal;
    }
    match prefix_origin {
        PREFIX_ORIGIN_MANUAL => AddressOrigin::Manual,
        PREFIX_ORIGIN_DHCP => AddressOrigin::Dhcp,
        PREFIX_ORIGIN_ROUTER_ADVERTISEMENT => AddressOrigin::RouterAdvertisement,
        _ => AddressOrigin::Other,
    }
}

/// Deprecated site-local resolvers Windows lists when no IPv6 DNS is configured.
fn is_placeholder_dns(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V6(v6) if v6.segments()[0] & 0xffc0 == 0xfec0)
}

/// Translate one adapter. Loopback adapters return `None`.
pub fn network_from_adapter(raw: &RawAdapter) -> Option<Network> {
    if raw.if_type == IF_TYPE_SOFTWARE_LOOPBACK {
        return None;
    }
    let name = if raw.friendly_name.trim().is_empty() {
        raw.description.clone()
    } else {
        raw.friendly_name.clone()
    };
    let state = windows_state(raw.oper_status);
    let mut network = Network::new(name, windows_kind(raw), state);
    network.description = (!raw.description.trim().is_empty() && raw.description != network.name)
        .then(|| raw.description.clone());
    network.mac = mac_label(&raw.mac);
    network.dhcp = Some(raw.dhcp_enabled);
    network.if_index = (raw.if_index != 0).then_some(raw.if_index);
    network.gateways = raw
        .gateways
        .iter()
        .filter_map(|b| parse_sockaddr(b))
        .collect();
    // IPv4 first for readability; DNS keeps the OS priority order.
    network.gateways.sort_by_key(IpAddr::is_ipv6);
    network.dns = raw
        .dns
        .iter()
        .filter_map(|b| parse_sockaddr(b))
        .filter(|ip| !is_placeholder_dns(ip))
        .collect();
    network.speed_bps =
        (state == LinkState::Up && raw.transmit_speed != 0 && raw.transmit_speed != u64::MAX)
            .then_some(raw.transmit_speed);
    for unicast in &raw.unicast {
        if matches!(unicast.dad_state, DAD_INVALID | DAD_DEPRECATED) {
            continue;
        }
        let Some(ip) = parse_sockaddr(&unicast.sockaddr) else {
            continue;
        };
        let Ok(mut address) = Address::new(ip, unicast.prefix_length) else {
            continue;
        };
        if network.addresses.iter().any(|known| known.ip == ip) {
            continue;
        }
        address.origin = Some(windows_origin(&address, unicast.prefix_origin));
        address.conflict = unicast.dad_state == DAD_DUPLICATE;
        network.addresses.push(address);
    }
    network
        .addresses
        .sort_by_key(|a| (!a.is_ipv4(), a.is_link_local(), a.ip));
    Some(network)
}

/// Connected physical adapters first, then by name; keeps the OS's natural grouping.
pub fn sort_networks(networks: &mut [Network]) {
    networks.sort_by(|a, b| {
        (
            !a.is_prominent(),
            a.state != LinkState::Up,
            a.name.to_lowercase(),
        )
            .cmp(&(
                !b.is_prominent(),
                b.state != LinkState::Up,
                b.name.to_lowercase(),
            ))
    });
}

// ---------------------------------------------------------------- Windows displays

#[derive(Clone, Copy, Debug, Default)]
pub struct RawSourceMode {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RawSignal {
    pub width: u32,
    pub height: u32,
    pub vsync_numerator: u32,
    pub vsync_denominator: u32,
    pub scanline_ordering: i32,
}

/// Values copied from one active `DISPLAYCONFIG_PATH_INFO` and its device info.
#[derive(Clone, Debug, Default)]
pub struct RawPath {
    /// Adapter LUID and source id; equal keys share one desktop (duplicate mode).
    pub source_key: (u32, i32, u32),
    /// GDI name such as `\\.\DISPLAY1`.
    pub source_name: Option<String>,
    pub source_mode: Option<RawSourceMode>,
    pub monitor_name: Option<String>,
    pub output_technology: i32,
    pub rotation: i32,
    pub scaling: i32,
    pub path_refresh: (u32, u32),
    pub path_scanline_ordering: i32,
    pub signal: Option<RawSignal>,
    pub hdr: Option<bool>,
    pub bits_per_channel: Option<u32>,
    pub os_scale_percent: Option<u32>,
    /// The monitor's EDID as stored by Windows; empty when not read.
    pub edid: Vec<u8>,
}

const OUTPUT_OTHER: i32 = -1;
const OUTPUT_INTERNAL: i32 = i32::MIN;

/// Connector label and display kind for `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`.
pub fn output_technology(value: i32) -> (Option<&'static str>, Option<DisplayKind>) {
    use DisplayKind::{External, Internal, Virtual};
    let (label, kind) = match value {
        0 => ("VGA", External),
        1 => ("S-Video", External),
        2 => ("Composite", External),
        3 => ("Component", External),
        4 => ("DVI", External),
        5 => ("HDMI", External),
        6 => ("Built-in (LVDS)", Internal),
        8 => ("D-Terminal", External),
        9 => ("SDI", External),
        10 => ("DisplayPort", External),
        11 => ("Built-in (eDP)", Internal),
        12 => ("UDI", External),
        13 => ("Built-in (UDI)", Internal),
        14 => ("SDTV dongle", External),
        15 => ("Miracast (wireless)", Virtual),
        16 => ("USB / indirect display", External),
        17 => ("Virtual / indirect display", Virtual),
        18 => ("DisplayPort over USB-C", External),
        OUTPUT_INTERNAL => ("Built-in", Internal),
        OUTPUT_OTHER => return (None, None),
        _ => return (None, None),
    };
    (Some(label), Some(kind))
}

fn rotation(value: i32) -> Option<Rotation> {
    match value {
        1 => Some(Rotation::None),
        2 => Some(Rotation::Cw90),
        3 => Some(Rotation::Cw180),
        4 => Some(Rotation::Cw270),
        _ => None,
    }
}

fn scan_format(value: i32) -> Option<ScanFormat> {
    match value {
        1 => Some(ScanFormat::Progressive),
        // UPPERFIELDFIRST shares INTERLACED's value 2.
        2 => Some(ScanFormat::InterlacedUpperFirst),
        3 => Some(ScanFormat::InterlacedLowerFirst),
        _ => None,
    }
}

fn gpu_scaling(value: i32) -> Option<String> {
    let label = match value {
        2 => "Centered",
        3 => "Stretched",
        4 => "Fit, aspect ratio preserved",
        5 => "Custom",
        128 => "Driver preferred",
        _ => return None,
    };
    Some(label.into())
}

fn reduced_rate(numerator: u32, denominator: u32) -> Option<RefreshRate> {
    if numerator == 0 || denominator == 0 {
        return None;
    }
    let divisor = gcd(numerator, denominator);
    RefreshRate::new(numerator / divisor, denominator / divisor).ok()
}

pub fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

/// Translate one active path. `index` numbers unnamed outputs.
pub fn display_from_path(index: usize, raw: &RawPath) -> Display {
    let (connector, kind) = output_technology(raw.output_technology);
    let source = raw
        .source_name
        .as_deref()
        .map(|name| name.trim_start_matches(r"\\.\").to_string())
        .filter(|name| !name.is_empty());
    let name = raw
        .monitor_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| match kind {
            Some(DisplayKind::Internal) => "Built-in display".into(),
            _ => match connector {
                Some(connector) => format!("{connector} output {}", index + 1),
                None => format!("Display output {}", index + 1),
            },
        });
    let signal_rate = raw
        .signal
        .and_then(|s| reduced_rate(s.vsync_numerator, s.vsync_denominator));
    let path_rate = reduced_rate(raw.path_refresh.0, raw.path_refresh.1);
    let signal_scan = raw.signal.and_then(|s| scan_format(s.scanline_ordering));
    Display {
        name,
        connector: connector.map(Into::into),
        kind,
        primary: raw.source_mode.map(|m| m.x == 0 && m.y == 0),
        source,
        desktop: raw
            .source_mode
            .filter(|m| m.width > 0 && m.height > 0)
            .map(|m| Pixels(m.width, m.height)),
        position: raw.source_mode.map(|m| (m.x, m.y)),
        signal: raw
            .signal
            .filter(|s| s.width > 0 && s.height > 0)
            .map(|s| Pixels(s.width, s.height)),
        refresh_rate: signal_rate.or(path_rate),
        scan_format: signal_scan.or_else(|| scan_format(raw.path_scanline_ordering)),
        rotation: rotation(raw.rotation),
        gpu_scaling: gpu_scaling(raw.scaling),
        os_scale_percent: raw.os_scale_percent,
        hdr: raw.hdr,
        bits_per_channel: raw.bits_per_channel.filter(|bits| *bits > 0),
        preferred: edid_preferred(&raw.edid).map(|(size, _)| size),
        preferred_refresh_rate: edid_preferred(&raw.edid).and_then(|(_, rate)| rate),
    }
}

// ---------------------------------------------------------------- EDID

/// The mode a screen asks for: the first detailed timing descriptor of its
/// EDID base block (bytes 54–71), which EDID 1.3 and later define as the
/// preferred timing. `None` for anything that is not a valid EDID with one.
pub fn edid_preferred(edid: &[u8]) -> Option<(Pixels, Option<RefreshRate>)> {
    const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    let base = edid.get(..128)?;
    if base[..8] != HEADER || base.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) != 0 {
        return None;
    }
    let d = &base[54..72];
    let clock_10khz = u32::from(u16::from_le_bytes([d[0], d[1]]));
    if clock_10khz == 0 {
        // A display descriptor (name, range limits), not a timing.
        return None;
    }
    let width = u32::from(d[2]) | (u32::from(d[4] >> 4) << 8);
    let h_blank = u32::from(d[3]) | (u32::from(d[4] & 0x0f) << 8);
    let lines = u32::from(d[5]) | (u32::from(d[7] >> 4) << 8);
    let v_blank = u32::from(d[6]) | (u32::from(d[7] & 0x0f) << 8);
    let interlaced = d[17] & 0x80 != 0;
    if width == 0 || lines == 0 {
        return None;
    }
    // Interlaced timings describe one field: the frame has twice the lines,
    // and the rate below is the field rate, as for 1080i59.94.
    let height = if interlaced { lines * 2 } else { lines };
    let total = (width + h_blank).checked_mul(lines + v_blank)?;
    Some((
        Pixels(width, height),
        reduced_rate(clock_10khz.checked_mul(10_000)?, total),
    ))
}

/// Registry key (under `HKEY_LOCAL_MACHINE`) holding the `EDID` value of the
/// monitor with this `DISPLAYCONFIG_TARGET_DEVICE_NAME.monitorDevicePath`, e.g.
/// `\\?\DISPLAY#DEL40F7#5&2bb8&0&UID4355#{e6f07b5f-…}` →
/// `SYSTEM\CurrentControlSet\Enum\DISPLAY\DEL40F7\5&2bb8&0&UID4355\Device Parameters`.
pub fn edid_registry_key(device_path: &str) -> Option<String> {
    let path = device_path.strip_prefix(r"\\?\")?;
    let mut parts = path.split('#');
    let (class, model, instance) = (parts.next()?, parts.next()?, parts.next()?);
    let safe = |part: &str| {
        !part.is_empty() && !part.contains(['\\', '/']) && part != ".." && part.len() <= 200
    };
    if !class.eq_ignore_ascii_case("DISPLAY") || !safe(model) || !safe(instance) {
        return None;
    }
    Some(format!(
        r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters"
    ))
}

/// Primary first, then left to right and top to bottom like the OS arrangement.
pub fn sort_displays(displays: &mut [Display]) {
    displays.sort_by_key(|d| {
        let (x, y) = d.position.unwrap_or((i32::MAX, i32::MAX));
        (d.primary != Some(true), x, y)
    });
}

// ---------------------------------------------------------------- macOS displays

/// Values copied from CoreGraphics for one active display.
#[derive(Clone, Copy, Debug, Default)]
pub struct RawMacDisplay {
    pub id: u32,
    /// Display this one mirrors (`CGDisplayMirrorsDisplay`), 0 for none.
    pub mirrors: u32,
    pub main: bool,
    pub builtin: bool,
    /// Top-left corner in points (`CGDisplayBounds`).
    pub origin: (f64, f64),
    /// Current mode: size in points and framebuffer pixels, refresh in Hz
    /// (0 when the panel does not report one).
    pub points: (usize, usize),
    pub pixels: (usize, usize),
    pub refresh_hz: f64,
    /// `CGDisplayRotation`, degrees clockwise.
    pub rotation: f64,
    /// Pixel size of the mode flagged native (`kDisplayModeNativeFlag`).
    pub native: Option<(usize, usize)>,
}

/// Translate one macOS display. macOS does not report the signal sent to the
/// screen, so `signal` stays unknown; the desktop is the framebuffer in pixels
/// and the native mode is the screen's preference.
pub fn display_from_mac(index: usize, raw: &RawMacDisplay) -> Display {
    let pixels = |(w, h): (usize, usize)| {
        let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
        (w > 0 && h > 0).then_some(Pixels(w, h))
    };
    let desktop = pixels(raw.pixels);
    let scale = (raw.points.0 > 0 && raw.pixels.0 > 0)
        .then(|| u32::try_from(raw.pixels.0 * 100 / raw.points.0).ok())
        .flatten();
    let refresh_rate = (raw.refresh_hz.is_finite() && raw.refresh_hz > 0.0)
        .then(|| reduced_rate((raw.refresh_hz * 1000.0).round() as u32, 1000))
        .flatten();
    let rotation = match raw.rotation.round() as i64 {
        0 => Some(Rotation::None),
        90 => Some(Rotation::Cw90),
        180 => Some(Rotation::Cw180),
        270 => Some(Rotation::Cw270),
        _ => None,
    };
    let source = if raw.mirrors != 0 {
        raw.mirrors
    } else {
        raw.id
    };
    Display {
        name: if raw.builtin {
            "Built-in display".into()
        } else {
            format!("Display {}", index + 1)
        },
        kind: Some(if raw.builtin {
            DisplayKind::Internal
        } else {
            DisplayKind::External
        }),
        primary: Some(raw.main),
        source: Some(format!("display {source}")),
        desktop,
        position: Some((raw.origin.0.round() as i32, raw.origin.1.round() as i32)),
        refresh_rate,
        scan_format: None,
        rotation,
        os_scale_percent: scale,
        preferred: raw.native.and_then(pixels),
        ..Display::default()
    }
}

// ---------------------------------------------------------------- computer

/// `Windows 11 Pro 24H2 (build 26100.2605)` from the registry's
/// `CurrentVersion` values. Windows 11 still calls itself "Windows 10" in
/// `ProductName`; builds from 22000 are Windows 11.
pub fn windows_version_label(
    product: Option<&str>,
    display_version: Option<&str>,
    build: Option<&str>,
    ubr: Option<u32>,
) -> Option<String> {
    let product = product.map(str::trim).filter(|p| !p.is_empty())?;
    let build_number = build.and_then(|b| b.trim().parse::<u32>().ok());
    let mut label = if build_number.is_some_and(|b| b >= 22_000) {
        product.replacen("Windows 10", "Windows 11", 1)
    } else {
        product.to_string()
    };
    if let Some(version) = display_version.map(str::trim).filter(|v| !v.is_empty()) {
        label.push(' ');
        label.push_str(version);
    }
    if let Some(build) = build_number {
        match ubr {
            Some(ubr) => label.push_str(&format!(" (build {build}.{ubr})")),
            None => label.push_str(&format!(" (build {build})")),
        }
    }
    Some(label)
}

/// Power from `SYSTEM_POWER_STATUS`: `ACLineStatus` (0 off, 1 on, 255
/// unknown), `BatteryFlag` (128 no battery, 255 unknown) and
/// `BatteryLifePercent` (0–100, 255 unknown).
pub fn windows_power(
    ac_line: u8,
    battery_flag: u8,
    percent: u8,
) -> (Option<PowerSource>, Option<u8>) {
    let source = match ac_line {
        0 => Some(PowerSource::Battery),
        1 => Some(PowerSource::Ac),
        _ => None,
    };
    let has_battery = battery_flag != 128 && battery_flag != 255;
    (source, (has_battery && percent <= 100).then_some(percent))
}

/// `PRETTY_NAME` from `/etc/os-release`, else `NAME` and `VERSION`.
pub fn parse_os_release(text: &str) -> Option<String> {
    let value = |key: &str| {
        text.lines().find_map(|line| {
            let rest = line.strip_prefix(key)?.strip_prefix('=')?;
            let rest = rest.trim().trim_matches('"').trim_matches('\'').trim();
            (!rest.is_empty()).then(|| rest.to_string())
        })
    };
    value("PRETTY_NAME").or_else(|| {
        let name = value("NAME")?;
        Some(match value("VERSION") {
            Some(version) => format!("{name} {version}"),
            None => name,
        })
    })
}

/// Whole seconds from `/proc/uptime` (`12345.67 54321.00`).
pub fn parse_proc_uptime(text: &str) -> Option<u64> {
    let seconds: f64 = text.split_whitespace().next()?.parse().ok()?;
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds as u64)
}

/// One `/sys/class/power_supply/*` entry.
#[derive(Clone, Debug, Default)]
pub struct RawSupply {
    /// `type`: `Mains`, `Battery`, `USB`…
    pub kind: String,
    /// `online` (mains and USB).
    pub online: Option<bool>,
    /// `status` (batteries): `Charging`, `Discharging`, `Full`…
    pub status: Option<String>,
    /// `capacity` in percent (batteries).
    pub capacity: Option<u8>,
    /// `scope`: `Device` for a mouse or headset battery, not the computer's.
    pub scope: Option<String>,
}

/// Power source and battery charge from the computer's own power supplies.
pub fn linux_power(supplies: &[RawSupply]) -> (Option<PowerSource>, Option<u8>) {
    let own = |s: &&RawSupply| s.scope.as_deref() != Some("Device");
    let battery = supplies
        .iter()
        .filter(own)
        .find(|s| s.kind.eq_ignore_ascii_case("Battery"));
    let mains_online = supplies
        .iter()
        .filter(own)
        .filter(|s| !s.kind.eq_ignore_ascii_case("Battery"))
        .filter_map(|s| s.online)
        .reduce(|a, b| a || b);
    let source = match (mains_online, battery) {
        (Some(true), _) => Some(PowerSource::Ac),
        (Some(false), Some(_)) => Some(PowerSource::Battery),
        (None, Some(b)) if b.status.as_deref() == Some("Discharging") => Some(PowerSource::Battery),
        (None, Some(b)) if matches!(b.status.as_deref(), Some("Charging" | "Full")) => {
            Some(PowerSource::Ac)
        }
        _ => None,
    };
    (
        source,
        battery.and_then(|b| b.capacity).filter(|p| *p <= 100),
    )
}

/// The description of the default sink in `pactl list sinks` output (run
/// with `LC_ALL=C`), given `pactl get-default-sink`.
pub fn parse_pactl_sinks(default: &str, list: &str) -> Option<String> {
    let default = default.trim();
    if default.is_empty() {
        return None;
    }
    let mut current = None::<&str>;
    for line in list.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix("Name:") {
            current = Some(name.trim());
        } else if let Some(description) = line.strip_prefix("Description:")
            && current == Some(default)
        {
            let description = description.trim();
            return (!description.is_empty()).then(|| description.to_string());
        }
    }
    None
}

/// `pmset -g batt` (macOS): `Now drawing from 'AC Power'` or
/// `'Battery Power'`, and a battery line with `NN%`.
pub fn parse_pmset_batt(text: &str) -> (Option<PowerSource>, Option<u8>) {
    let source = if text.contains("'AC Power'") {
        Some(PowerSource::Ac)
    } else if text.contains("'Battery Power'") {
        Some(PowerSource::Battery)
    } else {
        None
    };
    let percent = text
        .lines()
        .filter(|line| line.contains("InternalBattery"))
        .find_map(|line| {
            let end = line.find('%')?;
            let start = line[..end].rfind(|c: char| !c.is_ascii_digit())? + 1;
            line[start..end].parse::<u8>().ok()
        })
        .filter(|p| *p <= 100);
    (source, percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sockaddr_v4(octets: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; 16];
        bytes[0..2].copy_from_slice(&AF_INET.to_le_bytes());
        bytes[4..8].copy_from_slice(&octets);
        bytes
    }

    fn sockaddr_v6(ip: Ipv6Addr) -> Vec<u8> {
        let mut bytes = vec![0; 28];
        bytes[0..2].copy_from_slice(&AF_INET6.to_le_bytes());
        bytes[8..24].copy_from_slice(&ip.octets());
        bytes
    }

    fn unicast(sockaddr: Vec<u8>, prefix_length: u8, prefix_origin: i32) -> RawUnicast {
        RawUnicast {
            sockaddr,
            prefix_length,
            prefix_origin,
            suffix_origin: 0,
            dad_state: 4,
        }
    }

    #[test]
    fn sockaddr_parsing_handles_both_families_and_truncation() {
        assert_eq!(
            parse_sockaddr(&sockaddr_v4([192, 0, 2, 10])),
            Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)))
        );
        let v6: Ipv6Addr = "2001:db8::1".parse().unwrap();
        assert_eq!(parse_sockaddr(&sockaddr_v6(v6)), Some(IpAddr::V6(v6)));
        assert_eq!(parse_sockaddr(&sockaddr_v4([1, 2, 3, 4])[..6]), None);
        assert_eq!(parse_sockaddr(&[]), None);
        let mut unknown = sockaddr_v4([1, 2, 3, 4]);
        unknown[0] = 99;
        assert_eq!(parse_sockaddr(&unknown), None);
    }

    /// Recorded from a Windows 11 laptop with Ethernet, Wi-Fi, Hyper-V and a VPN.
    fn recorded_adapters() -> Vec<RawAdapter> {
        vec![
            RawAdapter {
                friendly_name: "Ethernet 2".into(),
                description: "Intel(R) Ethernet Connection I219-LM".into(),
                if_type: 6,
                oper_status: 1,
                hardware: Some(true),
                mac: vec![0x00, 0x00, 0x5e, 0x00, 0x53, 0x01],
                dhcp_enabled: false,
                unicast: vec![
                    unicast(sockaddr_v6("fe80::1".parse().unwrap()), 64, 2),
                    unicast(sockaddr_v4([192, 0, 2, 10]), 24, 1),
                    RawUnicast {
                        dad_state: 2,
                        ..unicast(sockaddr_v4([192, 0, 2, 11]), 24, 1)
                    },
                ],
                gateways: vec![
                    sockaddr_v6("fe80::1".parse().unwrap()),
                    sockaddr_v4([192, 0, 2, 1]),
                ],
                dns: vec![
                    sockaddr_v4([192, 0, 2, 53]),
                    sockaddr_v6("fec0:0:0:ffff::1".parse().unwrap()),
                ],
                transmit_speed: 1_000_000_000,
                if_index: 12,
            },
            RawAdapter {
                friendly_name: "Wi-Fi".into(),
                description: "Intel(R) Wi-Fi 6 AX201 160MHz".into(),
                if_type: 71,
                oper_status: 1,
                hardware: Some(true),
                dhcp_enabled: true,
                unicast: vec![unicast(sockaddr_v4([169, 254, 3, 4]), 16, 2)],
                transmit_speed: u64::MAX,
                ..RawAdapter::default()
            },
            RawAdapter {
                friendly_name: "vEthernet (Default Switch)".into(),
                description: "Hyper-V Virtual Ethernet Adapter".into(),
                if_type: 6,
                oper_status: 1,
                hardware: Some(false),
                ..RawAdapter::default()
            },
            RawAdapter {
                friendly_name: "Show VPN".into(),
                description: "WireGuard Tunnel".into(),
                if_type: 53,
                oper_status: 1,
                ..RawAdapter::default()
            },
            RawAdapter {
                friendly_name: "Ethernet".into(),
                description: "Realtek USB GbE Family Controller".into(),
                if_type: 6,
                oper_status: 2,
                hardware: Some(true),
                transmit_speed: 1_000_000_000,
                ..RawAdapter::default()
            },
            RawAdapter {
                friendly_name: "Loopback Pseudo-Interface 1".into(),
                if_type: 24,
                oper_status: 1,
                ..RawAdapter::default()
            },
            RawAdapter {
                friendly_name: String::new(),
                description: "Unnamed adapter".into(),
                if_type: 9999,
                oper_status: 5,
                ..RawAdapter::default()
            },
        ]
    }

    #[test]
    fn recorded_windows_adapters_translate_faithfully() {
        let mut networks: Vec<Network> = recorded_adapters()
            .iter()
            .filter_map(network_from_adapter)
            .collect();
        assert_eq!(networks.len(), 6, "loopback is skipped");
        sort_networks(&mut networks);
        let names: Vec<_> = networks.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Ethernet 2",
                "Wi-Fi",
                "Unnamed adapter",
                "Show VPN",
                "vEthernet (Default Switch)",
                "Ethernet"
            ]
        );

        let wired = &networks[0];
        assert_eq!(wired.kind, AdapterKind::Ethernet);
        assert_eq!(wired.state, LinkState::Up);
        assert_eq!(wired.mac.as_deref(), Some("00:00:5E:00:53:01"));
        assert_eq!(wired.dhcp, Some(false));
        assert_eq!(wired.speed_bps, Some(1_000_000_000));
        assert_eq!(
            wired.gateways,
            [
                IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
                IpAddr::V6("fe80::1".parse().unwrap())
            ]
        );
        assert_eq!(wired.dns, [IpAddr::V4(Ipv4Addr::new(192, 0, 2, 53))]);
        let ips: Vec<_> = wired.addresses.iter().map(|a| a.ip.to_string()).collect();
        assert_eq!(ips, ["192.0.2.10", "192.0.2.11", "fe80::1"]);
        assert_eq!(wired.addresses[0].origin, Some(AddressOrigin::Manual));
        assert!(!wired.addresses[0].conflict);
        assert!(wired.addresses[1].conflict);
        assert_eq!(wired.addresses[2].origin, Some(AddressOrigin::LinkLocal));
        assert_eq!(
            wired.description.as_deref(),
            Some("Intel(R) Ethernet Connection I219-LM")
        );

        let wifi = &networks[1];
        assert_eq!(wifi.kind, AdapterKind::WiFi);
        assert_eq!(wifi.speed_bps, None, "ULONG64_MAX means unknown");
        assert!(wifi.only_self_assigned_ipv4());

        let unnamed = &networks[2];
        assert_eq!(unnamed.kind, AdapterKind::Other);
        assert_eq!(unnamed.state, LinkState::Unknown);
        assert_eq!(unnamed.description, None, "description became the name");

        let unplugged = &networks[5];
        assert_eq!(unplugged.state, LinkState::Down);
        assert_eq!(unplugged.speed_bps, None);
        assert!(!unplugged.is_prominent());

        assert_eq!(networks[3].kind, AdapterKind::Tunnel);
        assert_eq!(networks[4].kind, AdapterKind::Virtual);
    }

    #[test]
    fn deprecated_and_invalid_addresses_are_skipped() {
        let raw = RawAdapter {
            friendly_name: "Ethernet".into(),
            if_type: 6,
            oper_status: 1,
            unicast: vec![
                RawUnicast {
                    dad_state: 3,
                    ..unicast(sockaddr_v4([10, 0, 0, 1]), 8, 3)
                },
                RawUnicast {
                    dad_state: 0,
                    ..unicast(sockaddr_v4([10, 0, 0, 2]), 8, 3)
                },
                unicast(sockaddr_v4([10, 0, 0, 3]), 8, 3),
                unicast(sockaddr_v4([10, 0, 0, 3]), 8, 3),
                unicast(sockaddr_v4([10, 0, 0, 4]), 40, 3),
                unicast(sockaddr_v6("2001:db8::5".parse().unwrap()), 64, 4),
                unicast(vec![1, 2, 3], 8, 3),
            ],
            ..RawAdapter::default()
        };
        let network = network_from_adapter(&raw).unwrap();
        let summary: Vec<_> = network
            .addresses
            .iter()
            .map(|a| (a.ip.to_string(), a.origin))
            .collect();
        assert_eq!(
            summary,
            [
                ("10.0.0.3".to_string(), Some(AddressOrigin::Dhcp)),
                (
                    "2001:db8::5".to_string(),
                    Some(AddressOrigin::RouterAdvertisement)
                ),
            ]
        );
    }

    #[test]
    fn unix_names_classify_common_adapters() {
        for (name, kind) in [
            ("eth0", AdapterKind::Ethernet),
            ("enp3s0", AdapterKind::Ethernet),
            ("wlp2s0", AdapterKind::WiFi),
            ("wg0", AdapterKind::Tunnel),
            ("utun3", AdapterKind::Tunnel),
            ("docker0", AdapterKind::Virtual),
            ("br-1234", AdapterKind::Virtual),
            ("wwan0", AdapterKind::Cellular),
            ("en0", AdapterKind::Other),
        ] {
            assert_eq!(kind_from_name(name), kind, "{name}");
        }
    }

    #[test]
    fn linux_route_tables_yield_default_gateways() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\n\
                  enp3s0\t00000000\t0102000A\t0003\t0\t0\t100\t00000000\n\
                  enp3s0\t0002000A\t00000000\t0001\t0\t0\t100\t00FFFFFF\n\
                  wlan0\t00000000\t00000000\t0001\t0\t0\t600\t00000000\n\
                  broken\n";
        assert_eq!(
            parse_proc_route(v4),
            [("enp3s0".to_string(), IpAddr::V4(Ipv4Addr::new(10, 0, 2, 1)))]
        );
        let v6 = "00000000000000000000000000000000 00 00000000000000000000000000000000 00 \
                  fe800000000000000000000000000001 00000400 00000001 00000000 00450003 enp3s0\n\
                  20010db8000000000000000000000000 40 00000000000000000000000000000000 00 \
                  00000000000000000000000000000000 00000100 00000001 00000000 00000001 enp3s0\n";
        assert_eq!(
            parse_proc_ipv6_route(v6),
            [("enp3s0".to_string(), IpAddr::V6("fe80::1".parse().unwrap()))]
        );
    }

    #[test]
    fn output_names_identify_connectors() {
        assert_eq!(
            connector_from_output_name("HDMI-A-1"),
            (Some("HDMI"), Some(DisplayKind::External))
        );
        assert_eq!(connector_from_output_name("DP-2").0, Some("DisplayPort"));
        assert_eq!(
            connector_from_output_name("eDP-1").1,
            Some(DisplayKind::Internal)
        );
        assert_eq!(connector_from_output_name("DVI-D-1").0, Some("DVI"));
        assert_eq!(connector_from_output_name("VGA-1").0, Some("VGA"));
        assert_eq!(
            connector_from_output_name("Virtual-1").1,
            Some(DisplayKind::Virtual)
        );
        assert_eq!(connector_from_output_name("weird"), (None, None));
    }

    /// Recorded from a Windows 11 PC: 1080p desktop scaled to a 4K projector over
    /// HDMI, a primary DisplayPort monitor rotated to portrait, a duplicate of the
    /// primary on an unnamed SDI converter, and a laptop panel.
    /// A minimal EDID base block whose preferred timing is CEA 1080p60
    /// (148.5 MHz, 2200 × 1125 total).
    fn edid_1080p() -> Vec<u8> {
        let mut edid = vec![0u8; 128];
        edid[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        edid[18] = 1;
        edid[19] = 4;
        let dtd = [
            0x02, 0x3a, // 14 850 × 10 kHz
            0x80, 0x18, 0x71, // 1920 active, 280 blanking
            0x38, 0x2d, 0x40, // 1080 lines, 45 blanking
            0x58, 0x2c, 0x45, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1e,
        ];
        edid[54..72].copy_from_slice(&dtd);
        let sum = edid[..127].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        edid[127] = 0u8.wrapping_sub(sum);
        edid
    }

    #[test]
    fn mac_displays_keep_signal_unknown() {
        let laptop = display_from_mac(
            0,
            &RawMacDisplay {
                id: 1,
                main: true,
                builtin: true,
                points: (1512, 982),
                pixels: (3024, 1964),
                refresh_hz: 120.0,
                native: Some((3024, 1964)),
                ..RawMacDisplay::default()
            },
        );
        assert_eq!(laptop.name, "Built-in display");
        assert_eq!(laptop.kind, Some(DisplayKind::Internal));
        assert_eq!(laptop.desktop, Some(Pixels(3024, 1964)));
        assert_eq!(laptop.signal, None);
        assert_eq!(laptop.os_scale_percent, Some(200));
        assert_eq!(
            laptop.refresh_rate.map(|r| r.label()).as_deref(),
            Some("120 Hz")
        );
        assert_eq!(laptop.preferred, Some(Pixels(3024, 1964)));
        let mirror = display_from_mac(
            1,
            &RawMacDisplay {
                id: 5,
                mirrors: 1,
                origin: (-1920.0, 0.0),
                points: (1920, 1080),
                pixels: (1920, 1080),
                refresh_hz: 59.94,
                rotation: 90.0,
                ..RawMacDisplay::default()
            },
        );
        assert_eq!(mirror.name, "Display 2");
        assert_eq!(mirror.source, laptop.source, "a mirror shares its source");
        assert_eq!(mirror.position, Some((-1920, 0)));
        assert_eq!(mirror.rotation, Some(Rotation::Cw90));
        assert_eq!(
            mirror.refresh_rate.map(|r| r.label()).as_deref(),
            Some("59.94 Hz")
        );
        assert_eq!(display_from_mac(2, &RawMacDisplay::default()).desktop, None);
    }

    #[test]
    fn computer_facts_translate() {
        assert_eq!(
            windows_version_label(
                Some("Windows 10 Pro"),
                Some("24H2"),
                Some("26100"),
                Some(2605)
            )
            .as_deref(),
            Some("Windows 11 Pro 24H2 (build 26100.2605)")
        );
        assert_eq!(
            windows_version_label(
                Some("Windows 10 Enterprise LTSC 2021"),
                Some("21H2"),
                Some("19044"),
                None
            )
            .as_deref(),
            Some("Windows 10 Enterprise LTSC 2021 21H2 (build 19044)")
        );
        assert_eq!(windows_version_label(None, Some("24H2"), None, None), None);

        assert_eq!(windows_power(1, 128, 255), (Some(PowerSource::Ac), None));
        assert_eq!(
            windows_power(0, 0, 64),
            (Some(PowerSource::Battery), Some(64))
        );
        assert_eq!(windows_power(255, 255, 255), (None, None));

        let release = "NAME=\"Ubuntu\"\nVERSION=\"24.04.1 LTS (Noble Numbat)\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n";
        assert_eq!(
            parse_os_release(release).as_deref(),
            Some("Ubuntu 24.04.1 LTS")
        );
        assert_eq!(
            parse_os_release("NAME=Arch\nVERSION=rolling\n").as_deref(),
            Some("Arch rolling")
        );
        assert_eq!(parse_os_release(""), None);
        assert_eq!(parse_proc_uptime("12345.67 54321.00\n"), Some(12345));
        assert_eq!(parse_proc_uptime("x"), None);

        let supply =
            |kind: &str, online, status: Option<&str>, capacity, scope: Option<&str>| RawSupply {
                kind: kind.into(),
                online,
                status: status.map(Into::into),
                capacity,
                scope: scope.map(Into::into),
            };
        let laptop = [
            supply("Mains", Some(false), None, None, None),
            supply("Battery", None, Some("Discharging"), Some(64), None),
            supply(
                "Battery",
                None,
                Some("Discharging"),
                Some(10),
                Some("Device"),
            ),
        ];
        assert_eq!(linux_power(&laptop), (Some(PowerSource::Battery), Some(64)));
        let charging = [supply("Battery", None, Some("Charging"), Some(80), None)];
        assert_eq!(linux_power(&charging), (Some(PowerSource::Ac), Some(80)));
        assert_eq!(linux_power(&[]), (None, None));
        let mouse_only = [supply(
            "Battery",
            None,
            Some("Discharging"),
            Some(5),
            Some("Device"),
        )];
        assert_eq!(linux_power(&mouse_only), (None, None));

        let sinks = "Sink #1\n\tName: alsa_output.usb\n\tDescription: USB Audio\nSink #2\n\tName: alsa_output.hdmi\n\tDescription: HDMI / DisplayPort\n";
        assert_eq!(
            parse_pactl_sinks("alsa_output.hdmi\n", sinks).as_deref(),
            Some("HDMI / DisplayPort")
        );
        assert_eq!(parse_pactl_sinks("missing", sinks), None);
        assert_eq!(parse_pactl_sinks("", sinks), None);

        let pmset = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1234)\t87%; discharging; 4:12 remaining present: true\n";
        assert_eq!(
            parse_pmset_batt(pmset),
            (Some(PowerSource::Battery), Some(87))
        );
        assert_eq!(
            parse_pmset_batt("Now drawing from 'AC Power'\n"),
            (Some(PowerSource::Ac), None)
        );
    }

    #[test]
    fn edid_preferred_timing_is_read_and_checked() {
        let edid = edid_1080p();
        let (size, rate) = edid_preferred(&edid).unwrap();
        assert_eq!(size, Pixels(1920, 1080));
        assert_eq!(rate.unwrap().label(), "60 Hz");
        // Interlaced: the descriptor gives one field.
        let mut interlaced = edid.clone();
        interlaced[59] = 0x1c; // 540 lines per field
        interlaced[61] = 0x20;
        interlaced[71] |= 0x80;
        let sum = interlaced[..127]
            .iter()
            .fold(0u8, |s, b| s.wrapping_add(*b));
        interlaced[127] = 0u8.wrapping_sub(sum);
        assert_eq!(edid_preferred(&interlaced).unwrap().0, Pixels(1920, 1080));
        // Bad checksum, wrong header, too short, or a non-timing descriptor.
        let mut broken = edid.clone();
        broken[100] ^= 1;
        assert_eq!(edid_preferred(&broken), None);
        assert_eq!(edid_preferred(&edid[..100]), None);
        assert_eq!(edid_preferred(&[0u8; 128]), None);
        let mut name_only = edid.clone();
        name_only[54] = 0;
        name_only[55] = 0;
        let sum = name_only[..127].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        name_only[127] = 0u8.wrapping_sub(sum);
        assert_eq!(edid_preferred(&name_only), None);
    }

    #[test]
    fn edid_registry_keys_come_from_monitor_paths() {
        assert_eq!(
            edid_registry_key(
                r"\\?\DISPLAY#DEL40F7#5&2bb8a5a0&0&UID4355#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}"
            )
            .as_deref(),
            Some(
                r"SYSTEM\CurrentControlSet\Enum\DISPLAY\DEL40F7\5&2bb8a5a0&0&UID4355\Device Parameters"
            )
        );
        for bad in [
            "",
            r"DISPLAY#DEL40F7#x#{g}",
            r"\\?\USB#DEL40F7#x#{g}",
            r"\\?\DISPLAY#..#x#{g}",
            r"\\?\DISPLAY#A\B#x#{g}",
            r"\\?\DISPLAY#DEL40F7",
        ] {
            assert_eq!(edid_registry_key(bad), None, "{bad}");
        }
    }

    fn recorded_paths() -> Vec<RawPath> {
        vec![
            RawPath {
                source_key: (1, 0, 1),
                source_name: Some(r"\\.\DISPLAY2".into()),
                source_mode: Some(RawSourceMode {
                    width: 1920,
                    height: 1080,
                    x: 1080,
                    y: 0,
                }),
                monitor_name: Some("EPSON PJ".into()),
                output_technology: 5,
                rotation: 1,
                scaling: 3,
                path_refresh: (60_000, 1_001),
                path_scanline_ordering: 1,
                signal: Some(RawSignal {
                    width: 3840,
                    height: 2160,
                    vsync_numerator: 59_940_059,
                    vsync_denominator: 1_000_000,
                    scanline_ordering: 1,
                }),
                hdr: Some(false),
                bits_per_channel: Some(8),
                os_scale_percent: Some(100),
                edid: edid_1080p(),
            },
            RawPath {
                source_key: (1, 0, 0),
                source_name: Some(r"\\.\DISPLAY1".into()),
                source_mode: Some(RawSourceMode {
                    width: 1080,
                    height: 1920,
                    x: 0,
                    y: 0,
                }),
                monitor_name: Some("DELL U2720Q".into()),
                output_technology: 10,
                rotation: 2,
                scaling: 1,
                path_refresh: (60, 1),
                signal: Some(RawSignal {
                    width: 1920,
                    height: 1080,
                    vsync_numerator: 60,
                    vsync_denominator: 1,
                    scanline_ordering: 1,
                }),
                hdr: Some(true),
                bits_per_channel: Some(10),
                os_scale_percent: Some(150),
                ..RawPath::default()
            },
            RawPath {
                source_key: (1, 0, 0),
                source_name: Some(r"\\.\DISPLAY1".into()),
                source_mode: Some(RawSourceMode {
                    width: 1080,
                    height: 1920,
                    x: 0,
                    y: 0,
                }),
                monitor_name: Some(String::new()),
                output_technology: 9,
                rotation: 1,
                scaling: 4,
                path_refresh: (25, 1),
                path_scanline_ordering: 2,
                signal: Some(RawSignal {
                    width: 1920,
                    height: 1080,
                    vsync_numerator: 0,
                    vsync_denominator: 0,
                    scanline_ordering: 0,
                }),
                ..RawPath::default()
            },
            RawPath {
                source_key: (1, 0, 2),
                source_name: None,
                source_mode: None,
                output_technology: OUTPUT_INTERNAL,
                rotation: 0,
                signal: None,
                bits_per_channel: Some(0),
                ..RawPath::default()
            },
        ]
    }

    #[test]
    fn recorded_windows_paths_keep_desktop_and_signal_separate() {
        let mut displays: Vec<Display> = recorded_paths()
            .iter()
            .enumerate()
            .map(|(i, raw)| display_from_path(i, raw))
            .collect();
        sort_displays(&mut displays);
        let names: Vec<_> = displays.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "DELL U2720Q",
                "SDI output 3",
                "EPSON PJ",
                "Built-in display"
            ]
        );

        let portrait = &displays[0];
        assert_eq!(portrait.primary, Some(true));
        assert_eq!(portrait.source.as_deref(), Some("DISPLAY1"));
        assert_eq!(portrait.rotation, Some(Rotation::Cw90));
        assert!(
            !portrait.differs(),
            "rotation alone is not a size difference"
        );
        assert!(portrait.matches());
        assert_eq!(portrait.hdr, Some(true));
        assert_eq!(portrait.bits_per_channel, Some(10));
        assert_eq!(portrait.os_scale_percent, Some(150));
        assert_eq!(portrait.gpu_scaling, None, "identity scaling is not shown");

        let sdi = &displays[1];
        assert_eq!(sdi.connector.as_deref(), Some("SDI"));
        assert_eq!(
            sdi.timing_label().as_deref(),
            Some("25 Hz · Interlaced · upper field first")
        );
        assert!(
            sdi.differs(),
            "unrotated portrait desktop on landscape signal"
        );
        assert_eq!(
            crate::model::duplicates_of(&displays, &displays[0]),
            ["SDI output 3"]
        );

        let projector = &displays[2];
        assert_eq!(projector.primary, Some(false));
        assert_eq!(projector.desktop, Some(Pixels(1920, 1080)));
        assert_eq!(projector.signal, Some(Pixels(3840, 2160)));
        // The EDID preference is kept apart from the signal actually sent.
        assert_eq!(projector.preferred, Some(Pixels(1920, 1080)));
        assert_eq!(
            projector
                .preferred_refresh_rate
                .map(|r| r.label())
                .as_deref(),
            Some("60 Hz")
        );
        assert!(projector.differs());
        assert_eq!(projector.gpu_scaling.as_deref(), Some("Stretched"));
        assert_eq!(
            projector.timing_label().as_deref(),
            Some("59.94 Hz · Progressive")
        );
        assert_eq!(projector.kind, Some(DisplayKind::External));

        let panel = &displays[3];
        assert_eq!(panel.kind, Some(DisplayKind::Internal));
        assert_eq!(panel.connector.as_deref(), Some("Built-in"));
        assert_eq!(
            (panel.desktop, panel.signal, panel.primary),
            (None, None, None)
        );
        assert_eq!(panel.rotation, None);
        assert_eq!(panel.bits_per_channel, None);
        assert_eq!(panel.timing_label(), None);
    }

    #[test]
    fn output_technology_table_covers_known_and_unknown_values() {
        for value in [
            0,
            1,
            2,
            3,
            4,
            5,
            6,
            8,
            9,
            10,
            11,
            12,
            13,
            14,
            15,
            16,
            17,
            18,
            OUTPUT_INTERNAL,
        ] {
            assert!(output_technology(value).0.is_some(), "{value}");
        }
        assert_eq!(output_technology(OUTPUT_OTHER), (None, None));
        assert_eq!(output_technology(7), (None, None));
        assert_eq!(
            display_from_path(
                4,
                &RawPath {
                    output_technology: 7,
                    ..RawPath::default()
                }
            )
            .name,
            "Display output 5"
        );
        for (value, label) in [(2, "Centered"), (5, "Custom"), (128, "Driver preferred")] {
            assert_eq!(gpu_scaling(value).as_deref(), Some(label));
        }
        assert_eq!(rotation(3), Some(Rotation::Cw180));
        assert_eq!(rotation(4), Some(Rotation::Cw270));
        assert_eq!(scan_format(3), Some(ScanFormat::InterlacedLowerFirst));
    }
}
