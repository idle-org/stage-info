//! Linux collectors: `getifaddrs`, core Wayland outputs, and X11 RandR.
use crate::model::{Address, Display, Network, Pixels, RefreshRate, ScanFormat, Snapshot};
use std::{collections::BTreeMap, ffi::CStr, net::Ipv4Addr, ptr};

pub fn collect() -> Result<Snapshot, String> {
    let networks = network_interfaces()?;
    let mut notes = Vec::new();
    let displays = match active_displays() {
        Ok(displays) => displays,
        Err(error) => {
            notes.push(error);
            Vec::new()
        }
    };
    Ok(Snapshot {
        networks,
        displays,
        notes,
    })
}

fn network_interfaces() -> Result<Vec<Network>, String> {
    let mut head = ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer and is freed exactly once by `IfAddrs`.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(format!(
            "Cannot read Linux network interfaces: {}",
            std::io::Error::last_os_error()
        ));
    }
    struct IfAddrs(*mut libc::ifaddrs);
    impl Drop for IfAddrs {
        fn drop(&mut self) {
            // SAFETY: the pointer came from a successful `getifaddrs` call.
            unsafe { libc::freeifaddrs(self.0) };
        }
    }
    let guard = IfAddrs(head);
    let mut grouped: BTreeMap<String, Vec<Address>> = BTreeMap::new();
    let mut item = guard.0;
    while !item.is_null() {
        // SAFETY: each node is owned by the live `IfAddrs` list.
        let current = unsafe { &*item };
        if !current.ifa_name.is_null() && current.ifa_flags & libc::IFF_LOOPBACK as u32 == 0 {
            // SAFETY: `ifa_name` is a NUL-terminated string for the life of the list.
            let name = unsafe { CStr::from_ptr(current.ifa_name) }
                .to_string_lossy()
                .into_owned();
            let addresses = grouped.entry(name).or_default();
            if let (Some(address), Some(netmask)) = (
                ipv4_address(current.ifa_addr),
                ipv4_address(current.ifa_netmask),
            ) {
                let ip = Ipv4Addr::from(address.to_ne_bytes());
                if let Some(prefix) = prefix_from_mask(netmask)
                    && !addresses.iter().any(|known| known.ip == ip)
                {
                    addresses.push(Address::new(ip, prefix)?);
                }
            }
        }
        item = current.ifa_next;
    }
    Ok(grouped
        .into_iter()
        .map(|(name, mut addresses)| {
            addresses.sort_by_key(|address| address.ip);
            Network { name, addresses }
        })
        .collect())
}

fn ipv4_address(address: *const libc::sockaddr) -> Option<u32> {
    if address.is_null() {
        return None;
    }
    // SAFETY: the family is read from the common `sockaddr` prefix.
    if unsafe { (*address).sa_family } as i32 != libc::AF_INET {
        return None;
    }
    // SAFETY: `getifaddrs` supplies a `sockaddr_in` for `AF_INET` entries.
    Some(unsafe { (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr })
}

fn prefix_from_mask(network_order: u32) -> Option<u8> {
    let mask = u32::from_be_bytes(network_order.to_ne_bytes());
    let prefix = mask.leading_ones() as u8;
    let expected = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    (mask == expected).then_some(prefix)
}

fn active_displays() -> Result<Vec<Display>, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE").is_ok_and(|value| value == "wayland");
    if wayland {
        wayland_displays().map_err(|error| {
            format!(
                "Linux network information is available, but the Wayland compositor did not expose output modes: {error}"
            )
        })
    } else if std::env::var_os("DISPLAY").is_some() {
        x11_displays().map_err(|error| {
            format!(
                "Linux network information is available, but X11 RandR display collection failed: {error}"
            )
        })
    } else {
        Err("Linux network information is available. Display signal details need an active Wayland or X11 desktop session.".into())
    }
}

#[derive(Default)]
struct WaylandOutput {
    name: Option<String>,
    description: Option<String>,
    make_model: Option<String>,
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
            let name = output
                .name
                .or(output.description)
                .or(output.make_model)
                .unwrap_or_else(|| format!("Wayland output {id}"));
            Some(Display {
                name,
                desktop: None,
                signal: Some(Pixels(width, height)),
                refresh_rate: RefreshRate::new(refresh_millihertz, 1_000).ok(),
                scan_format: None,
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
            wl_output::Event::Geometry { make, model, .. } => {
                output.make_model = Some(format!("{make} {model}"));
            }
            _ => {}
        }
    }
}

fn x11_displays() -> Result<Vec<Display>, String> {
    use x11rb::{
        connection::Connection as _,
        protocol::randr::{self, ConnectionExt as _},
    };
    let (connection, screen_index) = x11rb::connect(None).map_err(|error| error.to_string())?;
    let root = connection.setup().roots[screen_index].root;
    let resources = connection
        .randr_get_screen_resources_current(root)
        .map_err(|error| error.to_string())?
        .reply()
        .map_err(|error| error.to_string())?;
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
        displays.push(Display {
            name: String::from_utf8_lossy(&output.name).into_owned(),
            desktop: Some(Pixels(u32::from(crtc.width), u32::from(crtc.height))),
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

fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_must_be_contiguous() {
        assert_eq!(
            prefix_from_mask(u32::from_ne_bytes([255, 255, 255, 0])),
            Some(24)
        );
        assert_eq!(prefix_from_mask(u32::from_ne_bytes([0, 0, 0, 0])), Some(0));
        assert_eq!(prefix_from_mask(u32::from_ne_bytes([255, 0, 255, 0])), None);
    }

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
}
