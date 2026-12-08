//! Read-only information model, platform collectors, plain-text summary and
//! portable preferences for Stage Info.
pub mod config;
#[cfg(feature = "desktop")]
pub mod gui;
pub mod model;
pub mod platform;
pub mod report;
