//! Windows collectors: IP Helper `GetAdaptersAddresses` for networks and
//! `QueryDisplayConfig`/`DisplayConfigGetDeviceInfo` for displays.
//!
//! Every native value is copied into the plain records of [`super::classify`]
//! before interpretation, so translation rules are tested on every host.
use super::classify::{
    RawAdapter, RawPath, RawSignal, RawSourceMode, RawUnicast, display_from_path,
    edid_registry_key, network_from_adapter, sort_displays, sort_networks,
};
use crate::model::{Display, Network, Snapshot};
use std::ffi::c_void;
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
            DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
            DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
            DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
            GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
        },
        Foundation::{
            ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_DATA, ERROR_SUCCESS, LPARAM,
            LUID, RECT, WIN32_ERROR,
        },
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        NetworkManagement::IpHelper::{
            GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
            GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, GetIfEntry2,
            IP_ADAPTER_ADDRESSES_LH, IP_ADAPTER_DHCP_ENABLED, MIB_IF_ROW2,
        },
        Networking::WinSock::{AF_UNSPEC, SOCKET_ADDRESS},
        System::SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW},
        UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    },
    core::{BOOL, HRESULT, PWSTR},
};

const MAX_ATTEMPTS: usize = 5;
const PATH_MODE_IDX_INVALID: u32 = u32::MAX;

pub fn collect() -> Snapshot {
    Snapshot {
        computer: computer_name(),
        networks: network_interfaces(),
        displays: active_displays(),
        applications: Ok(Vec::new()),
        notes: Vec::new(),
        launchable: Vec::new(),
        system: None,
    }
}

pub(super) fn win32_message(code: u32) -> String {
    let message = windows::core::Error::from_hresult(HRESULT::from_win32(code)).message();
    format!("{} (Windows error {code})", message.trim())
}

fn computer_name() -> Option<String> {
    let mut size = 0u32;
    // SAFETY: a null buffer with size 0 asks for the required length.
    let _ = unsafe { GetComputerNameExW(ComputerNameDnsHostname, None, &mut size) };
    if size > 0 {
        let mut buffer = vec![0u16; size as usize];
        // SAFETY: `buffer` holds `size` UTF-16 units, as Windows requested.
        if unsafe {
            GetComputerNameExW(
                ComputerNameDnsHostname,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut size,
            )
        }
        .is_ok()
        {
            buffer.truncate(size as usize);
            if let Ok(name) = String::from_utf16(&buffer)
                && !name.is_empty()
            {
                return Some(name);
            }
        }
    }
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty())
}

// ------------------------------------------------------------------- network

fn network_interfaces() -> Result<Vec<Network>, String> {
    let flags = GET_ADAPTERS_ADDRESSES_FLAGS(
        GAA_FLAG_INCLUDE_GATEWAYS.0 | GAA_FLAG_SKIP_ANYCAST.0 | GAA_FLAG_SKIP_MULTICAST.0,
    );
    // Microsoft recommends starting with 15 KB; retry when adapters appear meanwhile.
    let mut size: u32 = 16 * 1024;
    for _ in 0..MAX_ATTEMPTS {
        // u64 elements keep the buffer aligned for IP_ADAPTER_ADDRESSES_LH.
        let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
        let head = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `head` points to `size` writable, aligned bytes.
        let result = unsafe {
            GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(head), &mut size)
        };
        match WIN32_ERROR(result) {
            ERROR_SUCCESS => {
                // SAFETY: Windows filled the buffer with a linked list it owns.
                let raws = unsafe { read_adapters(head) };
                let mut networks: Vec<Network> =
                    raws.iter().filter_map(network_from_adapter).collect();
                sort_networks(&mut networks);
                return Ok(networks);
            }
            ERROR_NO_DATA => return Ok(Vec::new()),
            ERROR_BUFFER_OVERFLOW => continue,
            _ => {
                return Err(format!(
                    "Windows did not list network adapters: {}",
                    win32_message(result)
                ));
            }
        }
    }
    Err("Windows kept changing the network adapter list; refresh again.".into())
}

/// # Safety
/// `head` must be the start of a list produced by a successful `GetAdaptersAddresses`.
unsafe fn read_adapters(head: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<RawAdapter> {
    let mut raws = Vec::new();
    let mut adapter = head;
    while !adapter.is_null() {
        // SAFETY: each node is valid while the caller's buffer lives.
        let a = unsafe { &*adapter };
        adapter = a.Next;
        let mut raw = RawAdapter {
            // SAFETY: Windows provides NUL-terminated strings or null pointers.
            friendly_name: unsafe { wide(a.FriendlyName) },
            description: unsafe { wide(a.Description) },
            if_type: a.IfType,
            oper_status: a.OperStatus.0,
            hardware: hardware_interface(a),
            mac: a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)].to_vec(),
            // SAFETY: `Flags` is the plain-integer view of the union.
            dhcp_enabled: unsafe { a.Anonymous2.Flags } & IP_ADAPTER_DHCP_ENABLED != 0,
            transmit_speed: a.TransmitLinkSpeed,
            // SAFETY: plain-integer view of the union, always valid.
            if_index: unsafe { a.Anonymous1.Anonymous.IfIndex },
            ..RawAdapter::default()
        };
        let mut unicast = a.FirstUnicastAddress;
        while !unicast.is_null() {
            // SAFETY: list nodes are owned by the same buffer.
            let u = unsafe { &*unicast };
            unicast = u.Next;
            raw.unicast.push(RawUnicast {
                sockaddr: unsafe { sockaddr_bytes(&u.Address) },
                prefix_length: u.OnLinkPrefixLength,
                prefix_origin: u.PrefixOrigin.0,
                suffix_origin: u.SuffixOrigin.0,
                dad_state: u.DadState.0,
            });
        }
        let mut gateway = a.FirstGatewayAddress;
        while !gateway.is_null() {
            // SAFETY: list nodes are owned by the same buffer.
            let g = unsafe { &*gateway };
            gateway = g.Next;
            raw.gateways.push(unsafe { sockaddr_bytes(&g.Address) });
        }
        let mut dns = a.FirstDnsServerAddress;
        while !dns.is_null() {
            // SAFETY: list nodes are owned by the same buffer.
            let d = unsafe { &*dns };
            dns = d.Next;
            raw.dns.push(unsafe { sockaddr_bytes(&d.Address) });
        }
        raws.push(raw);
    }
    raws
}

/// Hyper-V, VPN and Wi-Fi Direct adapters are software; the interface table knows.
fn hardware_interface(adapter: &IP_ADAPTER_ADDRESSES_LH) -> Option<bool> {
    // SAFETY: MIB_IF_ROW2 is plain data; zero is a valid initial value.
    let mut row: MIB_IF_ROW2 = unsafe { std::mem::zeroed() };
    row.InterfaceLuid = adapter.Luid;
    // SAFETY: `row` is a valid, writable MIB_IF_ROW2 with its LUID set.
    (unsafe { GetIfEntry2(&mut row) } == ERROR_SUCCESS)
        .then_some(row.InterfaceAndOperStatusFlags._bitfield & 1 != 0)
}

/// # Safety
/// `text` must be null or point to a NUL-terminated UTF-16 string.
unsafe fn wide(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: guaranteed by the caller.
    unsafe { text.to_string() }.unwrap_or_default()
}

/// # Safety
/// `address` must describe `iSockaddrLength` readable bytes or a null pointer.
unsafe fn sockaddr_bytes(address: &SOCKET_ADDRESS) -> Vec<u8> {
    let Ok(length) = usize::try_from(address.iSockaddrLength) else {
        return Vec::new();
    };
    if address.lpSockaddr.is_null() || length == 0 {
        return Vec::new();
    }
    // SAFETY: guaranteed by the caller.
    unsafe { std::slice::from_raw_parts(address.lpSockaddr.cast::<u8>(), length) }.to_vec()
}

// ------------------------------------------------------------------ displays

fn active_displays() -> Result<Vec<Display>, String> {
    let (paths, modes) = query_display_config()?;
    let scales = monitor_scales();
    let mut displays = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        let raw = read_path(path, &modes, &scales);
        displays.push(display_from_path(index, &raw));
    }
    if displays.is_empty() {
        return Err(
            "Windows reported no active display outputs. Remote desktop sessions and locked \
             screens can hide them."
                .into(),
        );
    }
    sort_displays(&mut displays);
    Ok(displays)
}

pub(super) type Config = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

/// Bounded retries: Microsoft documents that the sizes can change during hotplug.
pub(super) fn query_display_config() -> Result<Config, String> {
    for _ in 0..MAX_ATTEMPTS {
        let (mut path_count, mut mode_count) = (0u32, 0u32);
        // SAFETY: both out-pointers are valid.
        let sizes = unsafe {
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
        };
        if sizes != ERROR_SUCCESS {
            return Err(format!(
                "Windows did not report the display configuration: {}",
                win32_message(sizes.0)
            ));
        }
        // SAFETY: the structures are plain data; zero is a valid initial value.
        let mut paths =
            vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>() }; path_count as usize];
        let mut modes =
            vec![unsafe { std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>() }; mode_count as usize];
        // SAFETY: the arrays hold exactly the element counts passed alongside them.
        let result = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        match result {
            ERROR_SUCCESS => {
                paths.truncate(path_count as usize);
                modes.truncate(mode_count as usize);
                return Ok((paths, modes));
            }
            ERROR_INSUFFICIENT_BUFFER => continue,
            error => {
                return Err(format!(
                    "Windows did not report the display configuration: {}",
                    win32_message(error.0)
                ));
            }
        }
    }
    Err("The display configuration kept changing; refresh again.".into())
}

fn mode_at(
    modes: &[DISPLAYCONFIG_MODE_INFO],
    index: u32,
    kind: windows::Win32::Devices::Display::DISPLAYCONFIG_MODE_INFO_TYPE,
) -> Option<&DISPLAYCONFIG_MODE_INFO> {
    if index == PATH_MODE_IDX_INVALID {
        return None;
    }
    modes
        .get(usize::try_from(index).ok()?)
        .filter(|mode| mode.infoType == kind)
}

fn read_path(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
    scales: &[(String, u32)],
) -> RawPath {
    let source = &path.sourceInfo;
    let target = &path.targetInfo;
    // SAFETY: without QDC_VIRTUAL_MODE_AWARE the unions hold plain mode indices.
    let (source_index, target_index) =
        unsafe { (source.Anonymous.modeInfoIdx, target.Anonymous.modeInfoIdx) };
    let source_mode = mode_at(modes, source_index, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE).map(|m| {
        // SAFETY: the info type says this is a source mode.
        let s = unsafe { m.Anonymous.sourceMode };
        RawSourceMode {
            width: s.width,
            height: s.height,
            x: s.position.x,
            y: s.position.y,
        }
    });
    let signal = mode_at(modes, target_index, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET).map(|m| {
        // SAFETY: the info type says this is a target mode.
        let s = unsafe { m.Anonymous.targetMode }.targetVideoSignalInfo;
        RawSignal {
            width: s.activeSize.cx,
            height: s.activeSize.cy,
            vsync_numerator: s.vSyncFreq.Numerator,
            vsync_denominator: s.vSyncFreq.Denominator,
            scanline_ordering: s.scanLineOrdering.0,
        }
    });
    let source_name = source_name(source.adapterId, source.id);
    let (hdr, bits_per_channel) = advanced_color(target.adapterId, target.id);
    let os_scale_percent = source_name.as_ref().and_then(|name| {
        scales
            .iter()
            .find(|(device, _)| device.eq_ignore_ascii_case(name))
            .map(|(_, scale)| *scale)
    });
    RawPath {
        source_key: (
            source.adapterId.LowPart,
            source.adapterId.HighPart,
            source.id,
        ),
        source_name,
        source_mode,
        monitor_name: monitor_name(target.adapterId, target.id),
        edid: monitor_path(target.adapterId, target.id)
            .and_then(|path| read_edid(&path))
            .unwrap_or_default(),
        output_technology: target.outputTechnology.0,
        rotation: target.rotation.0,
        scaling: target.scaling.0,
        path_refresh: (target.refreshRate.Numerator, target.refreshRate.Denominator),
        path_scanline_ordering: target.scanLineOrdering.0,
        signal,
        hdr,
        bits_per_channel,
        os_scale_percent,
    }
}

/// Fill a device-info packet whose first field is the header.
fn device_info<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> Option<T> {
    // SAFETY: every DISPLAYCONFIG device-info packet is plain data.
    let mut packet: T = unsafe { std::mem::zeroed() };
    let header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: u32::try_from(size_of::<T>()).ok()?,
        adapterId: adapter,
        id,
    };
    let pointer = (&raw mut packet).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>();
    // SAFETY: T starts with the header, and the header states T's full size.
    unsafe {
        pointer.write(header);
        (DisplayConfigGetDeviceInfo(pointer) == 0).then_some(packet)
    }
}

fn utf16_field(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16(&units[..end])
        .ok()
        .filter(|text| !text.trim().is_empty())
}

pub(super) fn source_name(adapter: LUID, id: u32) -> Option<String> {
    device_info::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
        adapter,
        id,
    )
    .and_then(|p| utf16_field(&p.viewGdiDeviceName))
}

fn monitor_name(adapter: LUID, id: u32) -> Option<String> {
    device_info::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        adapter,
        id,
    )
    .and_then(|p| utf16_field(&p.monitorFriendlyDeviceName))
}

fn monitor_path(adapter: LUID, id: u32) -> Option<String> {
    device_info::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(
        DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        adapter,
        id,
    )
    .and_then(|p| utf16_field(&p.monitorDevicePath))
}

/// The monitor's EDID from its device registry key (read-only).
fn read_edid(device_path: &str) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY, RegGetValueW};
    let key: Vec<u16> = edid_registry_key(device_path)?
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let value: Vec<u16> = "EDID".encode_utf16().chain(Some(0)).collect();
    // EDID is 128 bytes per block; four blocks cover every common screen.
    let mut buffer = vec![0u8; 512];
    let mut size = buffer.len() as u32;
    // SAFETY: NUL-terminated key and value names; `buffer` holds `size` bytes.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            windows::core::PCWSTR(key.as_ptr()),
            windows::core::PCWSTR(value.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    buffer.truncate(size as usize);
    Some(buffer)
}

fn advanced_color(adapter: LUID, id: u32) -> (Option<bool>, Option<u32>) {
    device_info::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        adapter,
        id,
    )
    .map_or((None, None), |p| {
        // SAFETY: `value` is the plain-integer view of the bitfield union.
        let bits = unsafe { p.Anonymous.value };
        let supported = bits & 0b01 != 0;
        let enabled = bits & 0b10 != 0;
        (supported.then_some(enabled), Some(p.bitsPerColorChannel))
    })
}

/// GDI device name and effective OS scale in percent for each monitor.
fn monitor_scales() -> Vec<(String, u32)> {
    unsafe extern "system" fn visit(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the address of the Vec passed below, alive for the call.
        let found = unsafe { &mut *(data.0 as *mut Vec<(String, u32)>) };
        // SAFETY: MONITORINFOEXW is plain data; zero is valid before cbSize is set.
        let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
        // SAFETY: `info` is a correctly sized MONITORINFOEXW; out-pointers are valid.
        unsafe {
            if GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool()
                && GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
                && dpi_x > 0
                && let Some(name) = utf16_field(&info.szDevice)
            {
                found.push((name, (dpi_x * 100 + 48) / 96));
            }
        }
        BOOL(1)
    }
    let mut found: Vec<(String, u32)> = Vec::new();
    // SAFETY: the callback only uses `found` during this synchronous call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM((&raw mut found).cast::<c_void>() as isize),
        )
    };
    found
}
