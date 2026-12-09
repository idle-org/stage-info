//! Linux collectors: `getifaddrs` plus sysfs/procfs details, core Wayland outputs
//! and X11 RandR.
use super::classify::{
    connector_from_output_name, edid_preferred, gcd, parse_proc_ipv6_route, parse_proc_route,
    sort_displays, sort_networks,
};
use super::unix_net::network_interfaces;
use crate::model::{
    AdapterKind, Display, LinkState, Network, Pixels, RefreshRate, Rotation, ScanFormat, Snapshot,
};
use std::{collections::BTreeMap, fs, path::Path};

pub fn collect() -> Snapshot {
    let networks = network_interfaces().map(|mut networks| {
        enrich_networks(&mut networks);
        sort_networks(&mut networks);
        networks
    });
    Snapshot {
        computer: super::unix_hostname(),
        networks,
        displays: active_displays().map(|mut displays| {
            sort_displays(&mut displays);
            displays
        }),
        applications: Ok(Vec::new()),
        notes: Vec::new(),
        launchable: Vec::new(),
        system: None,
    }
}

fn enrich_networks(networks: &mut [Network]) {
    let mut gateways = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/net/route") {
        gateways.extend(parse_proc_route(&text));
    }
    if let Ok(text) = fs::read_to_string("/proc/net/ipv6_route") {
        gateways.extend(parse_proc_ipv6_route(&text));
    }
    for network in networks {
        let base = Path::new("/sys/class/net").join(&network.name);
        network.kind = sysfs_kind(&base, network.kind);
        network.gateways = gateways
            .iter()
            .filter(|(interface, _)| *interface == network.name)
            .map(|(_, ip)| *ip)
            .collect();
        network.speed_bps = (network.state == LinkState::Up)
            .then(|| fs::read_to_string(base.join("speed")).ok())
            .flatten()
            .and_then(|text| text.trim().parse::<i64>().ok())
            .filter(|mbps| *mbps > 0)
            .and_then(|mbps| u64::try_from(mbps).ok())
            .map(|mbps| mbps * 1_000_000);
    }
}

/// sysfs knows whether an interface is wireless, backed by a device, or software.
fn sysfs_kind(base: &Path, guess: AdapterKind) -> AdapterKind {
    if !base.exists() {
        return guess;
    }
    if base.join("wireless").exists() || base.join("phy80211").exists() {
        return AdapterKind::WiFi;
    }
    if base.join("device").exists() {
        return if guess == AdapterKind::Cellular {
            guess
        } else {
            AdapterKind::Ethernet
        };
    }
    // ARPHRD_NONE (WireGuard, tun), PPP, SIT, GRE and IP-in-IP tunnels.
    let link_type = fs::read_to_string(base.join("type")).unwrap_or_default();
    if matches!(
        link_type.trim(),
        "65534" | "512" | "768" | "776" | "778" | "823"
    ) || guess == AdapterKind::Tunnel
    {
        AdapterKind::Tunnel
    } else {
        AdapterKind::Virtual
    }
}

fn active_displays() -> Result<Vec<Display>, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value == "wayland");
    if wayland {
        wayland_displays()
            .map_err(|error| format!("The Wayland compositor did not expose output modes: {error}"))
    } else if std::env::var_os("DISPLAY").is_some() {
        x11_displays().map_err(|error| format!("X11 RandR display collection failed: {error}"))
    } else {
        Err("Display signal details need an active Wayland or X11 desktop session.".into())
    }
}

#[derive(Default)]
struct WaylandOutput {
    name: Option<String>,
    description: Option<String>,
    make_model: Option<String>,
    position: Option<(i32, i32)>,
    rotation: Option<Rotation>,
    current_mode: Option<(u32, u32, u32)>,
}

#[derive(Default)]
struct WaylandState {
    outputs: BTreeMap<u32, WaylandOutput>,
}

fn wayland_displays() -> Result<Vec<Display>, String> {
    use wayland_client::Connection;
    let connection = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let display = connection.display();
    let mut queue = connection.new_event_queue();
    let handle = queue.handle();
    let _registry = display.get_registry(&handle, ());
    let mut state = WaylandState::default();
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;

    let displays = state
        .outputs
        .into_iter()
        .filter_map(|(id, output)| {
            let (width, height, refresh_millihertz) = output.current_mode?;
            let (connector, kind) = output
                .name
                .as_deref()
                .map_or((None, None), connector_from_output_name);
            let preferred = output
                .name
                .as_deref()
                .and_then(sysfs_edid)
                .and_then(|edid| edid_preferred(&edid));
            let name = output
                .description
                .or(output.make_model)
                .or(output.name)
                .unwrap_or_else(|| format!("Wayland output {id}"));
            Some(Display {
                name,
                connector: connector.map(Into::into),
                kind,
                position: output.position,
                signal: Some(Pixels(width, height)),
                refresh_rate: RefreshRate::new(refresh_millihertz, 1_000).ok(),
                rotation: output.rotation,
                preferred: preferred.map(|(size, _)| size),
                preferred_refresh_rate: preferred.and_then(|(_, rate)| rate),
                ..Display::default()
            })
        })
        .collect::<Vec<_>>();
    if displays.is_empty() {
        Err("no active outputs were reported".into())
    } else {
        Ok(displays)
    }
}

use wayland_client::{
    Connection as WaylandConnection, Dispatch, Proxy as _, QueueHandle, WEnum,
    protocol::{wl_output, wl_registry},
};

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &WaylandConnection,
        handle: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == wl_output::WlOutput::interface().name => {
                state.outputs.entry(name).or_default();
                let _output =
                    registry.bind::<wl_output::WlOutput, _, _>(name, version.min(4), handle, name);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.outputs.remove(&name);
            }
            _ => {}
        }
    }
}

/// The EDID of a connector, e.g. `HDMI-A-1`, from `/sys/class/drm/card*-HDMI-A-1/edid`.
fn sysfs_edid(connector: &str) -> Option<Vec<u8>> {
    if connector.is_empty() || connector.contains('/') {
        return None;
    }
    let suffix = format!("-{connector}");
    fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(&suffix))
        .find_map(|entry| {
            fs::read(entry.path().join("edid"))
                .ok()
                .filter(|e| !e.is_empty())
        })
}

/// Wayland transforms are counter-clockwise; the model stores clockwise rotation.
fn wayland_rotation(transform: wl_output::Transform) -> Option<Rotation> {
    use wl_output::Transform as T;
    match transform {
        T::Normal | T::Flipped => Some(Rotation::None),
        T::_90 | T::Flipped90 => Some(Rotation::Cw270),
        T::_180 | T::Flipped180 => Some(Rotation::Cw180),
        T::_270 | T::Flipped270 => Some(Rotation::Cw90),
        _ => None,
    }
}

impl Dispatch<wl_output::WlOutput, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &WaylandConnection,
        _: &QueueHandle<Self>,
    ) {
        let output = state.outputs.entry(*id).or_default();
        match event {
            wl_output::Event::Mode {
                flags,
                width,
                height,
                refresh,
            } if matches!(flags, WEnum::Value(flags) if flags.contains(wl_output::Mode::Current))
                && width > 0
                && height > 0 =>
            {
                output.current_mode = Some((width as u32, height as u32, refresh.max(0) as u32));
            }
            wl_output::Event::Name { name } => output.name = Some(name),
            wl_output::Event::Description { description } => {
                output.description = Some(description);
            }
            wl_output::Event::Geometry {
                x,
                y,
                make,
                model,
                transform,
                ..
            } => {
                output.make_model = Some(format!("{make} {model}"));
                output.position = Some((x, y));
                if let WEnum::Value(transform) = transform {
                    output.rotation = wayland_rotation(transform);
                }
            }
            _ => {}
        }
    }
}

/// RandR rotations are counter-clockwise; the model stores clockwise rotation.
fn randr_rotation(bits: u16) -> Option<Rotation> {
    match bits & 0x0f {
        1 => Some(Rotation::None),
        2 => Some(Rotation::Cw270),
        4 => Some(Rotation::Cw180),
        8 => Some(Rotation::Cw90),
        _ => None,
    }
}

fn x11_displays() -> Result<Vec<Display>, String> {
    use x11rb::{
        connection::Connection as _,
        protocol::{
            randr::{self, ConnectionExt as _},
            xproto::ConnectionExt as _,
        },
    };
    let (connection, screen_index) = x11rb::connect(None).map_err(|error| error.to_string())?;
    let root = connection.setup().roots[screen_index].root;
    let resources = connection
        .randr_get_screen_resources_current(root)
        .map_err(|error| error.to_string())?
        .reply()
        .map_err(|error| error.to_string())?;
    let primary = connection
        .randr_get_output_primary(root)
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.output);
    let edid_atom = connection
        .intern_atom(true, b"EDID")
        .ok()
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.atom)
        .filter(|atom| *atom != x11rb::NONE);
    let mut displays = Vec::new();
    for output_id in &resources.outputs {
        let output = connection
            .randr_get_output_info(*output_id, resources.config_timestamp)
            .map_err(|error| error.to_string())?
            .reply()
            .map_err(|error| error.to_string())?;
        if output.connection != randr::Connection::CONNECTED || output.crtc == x11rb::NONE {
            continue;
        }
        let crtc = connection
            .randr_get_crtc_info(output.crtc, resources.config_timestamp)
            .map_err(|error| error.to_string())?
            .reply()
            .map_err(|error| error.to_string())?;
        let Some(mode) = resources.modes.iter().find(|mode| mode.id == crtc.mode) else {
            continue;
        };
        let flags = u32::from(mode.mode_flags);
        let interlaced = flags & u32::from(randr::ModeFlag::INTERLACE) != 0;
        let double_scan = flags & u32::from(randr::ModeFlag::DOUBLE_SCAN) != 0;
        let name = String::from_utf8_lossy(&output.name).into_owned();
        let (connector, kind) = connector_from_output_name(&name);
        let preferred = edid_atom
            .and_then(|atom| {
                connection
                    .randr_get_output_property(
                        *output_id,
                        atom,
                        x11rb::protocol::xproto::AtomEnum::ANY,
                        0,
                        128,
                        false,
                        false,
                    )
                    .ok()?
                    .reply()
                    .ok()
            })
            .and_then(|reply| edid_preferred(&reply.data));
        displays.push(Display {
            connector: connector.map(Into::into),
            kind,
            name,
            primary: primary.map(|primary| primary == *output_id),
            source: Some(format!("CRTC {}", output.crtc)),
            desktop: Some(Pixels(u32::from(crtc.width), u32::from(crtc.height))),
            position: Some((i32::from(crtc.x), i32::from(crtc.y))),
            signal: Some(Pixels(u32::from(mode.width), u32::from(mode.height))),
            refresh_rate: mode_refresh(
                mode.dot_clock,
                mode.htotal,
                mode.vtotal,
                interlaced,
                double_scan,
            ),
            scan_format: Some(if interlaced {
                ScanFormat::Interlaced
            } else {
                ScanFormat::Progressive
            }),
            rotation: randr_rotation(u16::from(crtc.rotation)),
            preferred: preferred.map(|(size, _)| size),
            preferred_refresh_rate: preferred.and_then(|(_, rate)| rate),
            ..Display::default()
        });
    }
    if displays.is_empty() {
        Err("no active outputs were reported".into())
    } else {
        Ok(displays)
    }
}

fn mode_refresh(
    dot_clock: u32,
    horizontal_total: u16,
    vertical_total: u16,
    interlaced: bool,
    double_scan: bool,
) -> Option<RefreshRate> {
    let mut numerator = dot_clock;
    let mut denominator = u32::from(horizontal_total).checked_mul(u32::from(vertical_total))?;
    if interlaced {
        numerator = numerator.checked_mul(2)?;
    }
    if double_scan {
        denominator = denominator.checked_mul(2)?;
    }
    if numerator == 0 || denominator == 0 {
        return None;
    }
    let divisor = gcd(numerator, denominator);
    RefreshRate::new(numerator / divisor, denominator / divisor).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn randr_refresh_accounts_for_interlace_and_double_scan() {
        assert_eq!(
            mode_refresh(148_500_000, 2_200, 1_125, false, false)
                .unwrap()
                .label(),
            "60 Hz"
        );
        assert_eq!(
            mode_refresh(74_250_000, 2_200, 1_125, true, false)
                .unwrap()
                .label(),
            "60 Hz"
        );
        assert_eq!(
            mode_refresh(148_500_000, 2_200, 1_125, false, true)
                .unwrap()
                .label(),
            "30 Hz"
        );
        assert!(mode_refresh(0, 0, 0, false, false).is_none());
    }

    #[test]
    fn rotations_convert_to_clockwise() {
        assert_eq!(randr_rotation(1), Some(Rotation::None));
        assert_eq!(randr_rotation(2), Some(Rotation::Cw270));
        assert_eq!(randr_rotation(4), Some(Rotation::Cw180));
        assert_eq!(randr_rotation(8 | 16), Some(Rotation::Cw90));
        assert_eq!(randr_rotation(0), None);
        assert_eq!(
            wayland_rotation(wl_output::Transform::_90),
            Some(Rotation::Cw270)
        );
        assert_eq!(
            wayland_rotation(wl_output::Transform::Flipped270),
            Some(Rotation::Cw90)
        );
        assert_eq!(
            wayland_rotation(wl_output::Transform::Flipped180),
            Some(Rotation::Cw180)
        );
        assert_eq!(
            wayland_rotation(wl_output::Transform::Normal),
            Some(Rotation::None)
        );
    }

    #[test]
    fn sysfs_kind_falls_back_to_the_name_guess_without_sysfs() {
        let missing = Path::new("/nonexistent/stage-info-test");
        assert_eq!(
            sysfs_kind(missing, AdapterKind::Tunnel),
            AdapterKind::Tunnel
        );
    }

    #[test]
    fn live_collection_never_panics() {
        let snapshot = collect();
        assert!(snapshot.networks.is_ok());
        // Display availability depends on the host session; either result is valid.
        let _ = snapshot.displays;
    }
}
