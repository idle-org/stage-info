//! Platform boundary. Native collectors are the next implementation milestone.
use crate::model::Snapshot;

pub fn collect() -> Result<Snapshot, String> {
    Err(format!(
        "Live collection is not implemented yet on {}. Open the demo to preview the interface.",
        std::env::consts::OS
    ))
}
