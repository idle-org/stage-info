//! Read-only information model, platform collectors, plain-text summary and
//! portable preferences for Stage Info.
pub mod config;
pub mod discovery;
#[cfg(feature = "desktop")]
pub mod gui;
pub mod model;
pub mod platform;
pub mod recover;
pub mod report;
pub mod tolerant;
