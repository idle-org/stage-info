//! Pure classification and translation rules, compiled and tested on every host.
//!
//! Native collectors copy raw OS values into the plain records below; the rules
//! that turn them into the shared model live here so they can be exercised with
//! recorded fixtures without the native API.
#![cfg_attr(not(windows), allow(dead_code))]
use crate::model::{
    AdapterKind, Address, AddressOrigin, Display, DisplayKind, LinkState, Network, Pixels,
    RefreshRate, Rotation, ScanFormat, mac_label,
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
    }
}

/// Primary first, then left to right and top to bottom like the OS arrangement.
pub fn sort_displays(displays: &mut [Display]) {
    displays.sort_by_key(|d| {
        let (x, y) = d.position.unwrap_or((i32::MAX, i32::MAX));
        (d.primary != Some(true), x, y)
    });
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
