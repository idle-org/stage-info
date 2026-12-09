//! Computer facts for a handover: operating system version, uptime, power
//! source and the default sound output. Read-only; each value is read on its
//! own and missing values stay unknown. Translation rules live in
//! [`super::classify`].
use crate::model::SystemInfo;

/// Read what this system exposes. Blocking (at most about a second for the
/// optional helper commands on Linux and macOS); call it off the UI thread.
pub fn collect() -> Option<SystemInfo> {
    let info = native::read();
    (info != SystemInfo::default()).then_some(info)
}

/// Run a helper command with `LC_ALL=C`; its output, or `None` when it is
/// missing, fails or takes longer than a second.
#[cfg(unix)]
fn run(program: &str, args: &[&str]) -> Option<String> {
    use std::{
        io::Read,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(windows)]
mod native {
    use crate::{
        model::SystemInfo,
        platform::classify::{windows_power, windows_version_label},
    };
    use windows::{
        Win32::{
            Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
            Foundation::ERROR_SUCCESS,
            Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender},
            System::{
                Com::{
                    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                    CoUninitialize, STGM_READ, StructuredStorage::PropVariantClear,
                },
                Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
                Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
                SystemInformation::GetTickCount64,
                Variant::VT_LPWSTR,
            },
        },
        core::PCWSTR,
    };

    const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn registry_text(key: &str, value: &str) -> Option<String> {
        let (key, value) = (wide(key), wide(value));
        let mut buffer = vec![0u16; 256];
        let mut size = (buffer.len() * 2) as u32;
        // SAFETY: NUL-terminated names; `buffer` holds `size` bytes.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if result != ERROR_SUCCESS {
            return None;
        }
        let units = &buffer[..(size as usize / 2).min(buffer.len())];
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        String::from_utf16(&units[..end]).ok()
    }

    fn registry_dword(key: &str, value: &str) -> Option<u32> {
        let (key, value) = (wide(key), wide(value));
        let mut data = 0u32;
        let mut size = 4u32;
        // SAFETY: NUL-terminated names; `data` holds 4 bytes.
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut data).cast()),
                Some(&mut size),
            )
        };
        (result == ERROR_SUCCESS).then_some(data)
    }

    /// Friendly name of the default playback device (Core Audio, read-only).
    fn audio_output() -> Option<String> {
        // SAFETY: COM is initialised for this (collection) thread only and
        // uninitialised below; every interface is released before that.
        unsafe {
            let initialised = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let name = (|| -> Option<String> {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
                let store = device.OpenPropertyStore(STGM_READ).ok()?;
                let mut value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
                let text = (value.Anonymous.Anonymous.vt == VT_LPWSTR)
                    .then(|| value.Anonymous.Anonymous.Anonymous.pwszVal.to_string().ok())
                    .flatten();
                let _ = PropVariantClear(&mut value);
                text.filter(|t| !t.trim().is_empty())
            })();
            if initialised {
                CoUninitialize();
            }
            name
        }
    }

    pub fn read() -> SystemInfo {
        let os_version = windows_version_label(
            registry_text(CURRENT_VERSION, "ProductName").as_deref(),
            registry_text(CURRENT_VERSION, "DisplayVersion").as_deref(),
            registry_text(CURRENT_VERSION, "CurrentBuildNumber").as_deref(),
            registry_dword(CURRENT_VERSION, "UBR"),
        );
        // SAFETY: no arguments.
        let uptime_seconds = Some(unsafe { GetTickCount64() } / 1000);
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: a writable SYSTEM_POWER_STATUS.
        let (power_source, battery_percent) =
            if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
                windows_power(
                    status.ACLineStatus,
                    status.BatteryFlag,
                    status.BatteryLifePercent,
                )
            } else {
                (None, None)
            };
        SystemInfo {
            os_version,
            uptime_seconds,
            power_source,
            battery_percent,
            audio_output: audio_output(),
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use crate::{
        model::SystemInfo,
        platform::classify::{
            RawSupply, linux_power, parse_os_release, parse_pactl_sinks, parse_proc_uptime,
        },
    };
    use std::fs;

    fn supplies() -> Vec<RawSupply> {
        let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
            return Vec::new();
        };
        let read = |dir: &std::path::Path, name: &str| {
            fs::read_to_string(dir.join(name))
                .ok()
                .map(|t| t.trim().to_string())
        };
        entries
            .flatten()
            .map(|entry| {
                let dir = entry.path();
                RawSupply {
                    kind: read(&dir, "type").unwrap_or_default(),
                    online: read(&dir, "online").map(|v| v == "1"),
                    status: read(&dir, "status"),
                    capacity: read(&dir, "capacity").and_then(|v| v.parse().ok()),
                    scope: read(&dir, "scope"),
                }
            })
            .collect()
    }

    fn os_version() -> Option<String> {
        let name = fs::read_to_string("/etc/os-release")
            .or_else(|_| fs::read_to_string("/usr/lib/os-release"))
            .ok()
            .and_then(|text| parse_os_release(&text));
        let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
            .ok()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        match (name, kernel) {
            (Some(name), Some(kernel)) => Some(format!("{name} (Linux {kernel})")),
            (name, kernel) => name.or(kernel.map(|k| format!("Linux {k}"))),
        }
    }

    /// PulseAudio or PipeWire's Pulse server, when `pactl` is installed.
    fn audio_output() -> Option<String> {
        let default = super::run("pactl", &["get-default-sink"])?;
        let list = super::run("pactl", &["list", "sinks"])?;
        parse_pactl_sinks(&default, &list)
    }

    pub fn read() -> SystemInfo {
        let (power_source, battery_percent) = linux_power(&supplies());
        SystemInfo {
            os_version: os_version(),
            uptime_seconds: fs::read_to_string("/proc/uptime")
                .ok()
                .and_then(|t| parse_proc_uptime(&t)),
            power_source,
            battery_percent,
            audio_output: audio_output(),
        }
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
mod native {
    use crate::model::SystemInfo;

    fn sysctl_text(name: &str) -> Option<String> {
        let name = std::ffi::CString::new(name).ok()?;
        let mut buffer = [0u8; 256];
        let mut size = buffer.len();
        // SAFETY: NUL-terminated name; `buffer` holds `size` bytes.
        let result = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if result != 0 {
            return None;
        }
        let end = buffer[..size].iter().position(|b| *b == 0).unwrap_or(size);
        let text = String::from_utf8_lossy(&buffer[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    fn uptime_seconds() -> Option<u64> {
        let name = std::ffi::CString::new("kern.boottime").ok()?;
        // SAFETY: timeval is plain data.
        let mut boot: libc::timeval = unsafe { std::mem::zeroed() };
        let mut size = size_of::<libc::timeval>();
        // SAFETY: NUL-terminated name; `boot` holds `size` bytes.
        let result = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                (&raw mut boot).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        (result == 0 && boot.tv_sec > 0)
            .then(|| now.saturating_sub(u64::try_from(boot.tv_sec).unwrap_or(now)))
    }

    pub fn read() -> SystemInfo {
        let os_version = if cfg!(target_os = "macos") {
            sysctl_text("kern.osproductversion").map(|v| format!("macOS {v}"))
        } else {
            match (sysctl_text("kern.ostype"), sysctl_text("kern.osrelease")) {
                (Some(kind), Some(release)) => Some(format!("{kind} {release}")),
                (kind, release) => kind.or(release),
            }
        };
        let (power_source, battery_percent) = if cfg!(target_os = "macos") {
            super::run("pmset", &["-g", "batt"]).map_or((None, None), |t| {
                crate::platform::classify::parse_pmset_batt(&t)
            })
        } else {
            (None, None)
        };
        SystemInfo {
            os_version,
            uptime_seconds: uptime_seconds(),
            power_source,
            battery_percent,
            audio_output: None,
        }
    }
}

#[cfg(not(any(windows, unix)))]
mod native {
    pub fn read() -> crate::model::SystemInfo {
        crate::model::SystemInfo::default()
    }
}
