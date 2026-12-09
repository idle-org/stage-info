//! Platform boundary for read-only collectors.
//!
//! [`collect`] never fails as a whole: each section carries its own result so a
//! display failure cannot hide working network information, and vice versa.
use crate::model::Snapshot;

pub mod apps;
pub mod classify;
pub mod display_mode;
pub mod net_change;

#[cfg(unix)]
mod unix_net;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
mod windows;

/// Read everything once with the catalog's default applications. Blocking:
/// call it off the UI thread.
pub fn collect() -> Snapshot {
    collect_with(&apps::default_specs())
}

/// Read everything once, monitoring `specs` (see [`apps::specs`]). Blocking.
pub fn collect_with(specs: &[apps::AppSpec]) -> Snapshot {
    let mut snapshot = collect_system();
    snapshot.applications = apps::collect(specs);
    snapshot
}

fn collect_system() -> Snapshot {
    #[cfg(windows)]
    {
        windows::collect()
    }
    #[cfg(target_os = "linux")]
    {
        linux::collect()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let mut networks = unix_net::network_interfaces();
        if let Ok(networks) = &mut networks {
            classify::sort_networks(networks);
        }
        Snapshot {
            computer: unix_hostname(),
            networks,
            displays: Err(format!(
                "Display signal collection is not implemented yet on {}.",
                std::env::consts::OS
            )),
            applications: Ok(Vec::new()),
            notes: Vec::new(),
            launchable: Vec::new(),
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let missing = format!(
            "Live collection is not implemented on {}. Open the demo to preview the interface.",
            std::env::consts::OS
        );
        Snapshot {
            computer: None,
            networks: Err(missing.clone()),
            displays: Err(missing.clone()),
            applications: Err(missing),
            notes: Vec::new(),
            launchable: Vec::new(),
        }
    }
}

#[cfg(unix)]
fn unix_hostname() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is writable for its full length.
    if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } != 0 {
        return None;
    }
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
    (!name.is_empty()).then_some(name)
}
