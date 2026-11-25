//! Platform boundary for read-only collectors.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::collect;

#[cfg(not(target_os = "linux"))]
use crate::model::Snapshot;

#[cfg(not(target_os = "linux"))]
pub fn collect() -> Result<Snapshot, String> {
    Err(format!(
        "Live collection is not implemented yet on {}. Open the demo to preview the interface.",
        std::env::consts::OS
    ))
}
