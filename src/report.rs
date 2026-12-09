//! Human-readable plain-text summary for pasting into chat, tickets or handovers.
//! It is not a versioned machine-readable format; see `docs/interfaces/stage-info.md`.
use crate::model::{Display, Network, Snapshot, duplicates_of, speed_label};
use std::fmt::Write as _;

/// Render the whole snapshot with the machine role (empty when not set).
/// `demo` adds an unmistakable heading.
pub fn text(snapshot: &Snapshot, role: &str, demo: bool) -> String {
    let mut out = String::new();
    if demo {
        out.push_str("DEMO DATA — example values, not this computer\n");
    }
    let computer = snapshot.computer.as_deref().unwrap_or("unknown computer");
    let _ = writeln!(out, "Stage Info {} — {computer}", env!("CARGO_PKG_VERSION"));
    if !role.is_empty() {
        let _ = writeln!(out, "Role: {role}");
    }

    out.push_str("\nNETWORK\n");
    match &snapshot.networks {
        Err(error) => {
            let _ = writeln!(out, "  Unavailable: {error}");
        }
        Ok(networks) if networks.is_empty() => out.push_str("  No network adapters found\n"),
        Ok(networks) => networks.iter().for_each(|n| network(&mut out, n)),
    }

    out.push_str("\nDISPLAYS\n");
    match &snapshot.displays {
        Err(error) => {
            let _ = writeln!(out, "  Unavailable: {error}");
        }
        Ok(displays) if displays.is_empty() => out.push_str("  No active displays found\n"),
        Ok(displays) => displays.iter().for_each(|d| display(&mut out, displays, d)),
    }

    out.push_str("\nAPPLICATIONS\n");
    match &snapshot.applications {
        Err(error) => {
            let _ = writeln!(out, "  Unavailable: {error}");
        }
        Ok(apps) if apps.is_empty() => out.push_str("  No show applications running\n"),
        Ok(apps) => {
            for app in apps {
                let mut line = format!("  {}", app.label());
                if app.instances > 1 {
                    let _ = write!(line, " ×{}", app.instances);
                }
                if let Some(detail) = &app.health_detail {
                    let _ = write!(line, "  ({detail})");
                }
                if let Some(title) = &app.title {
                    let _ = write!(line, "  — {title}");
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
    }

    if let Some(system) = &snapshot.system {
        out.push_str("\nCOMPUTER\n");
        let unknown = || "unavailable".to_string();
        let _ = writeln!(
            out,
            "  System   {}",
            system.os_version.clone().unwrap_or_else(unknown)
        );
        let _ = writeln!(
            out,
            "  Uptime   {}",
            system
                .uptime_seconds
                .map_or_else(unknown, crate::model::uptime_label)
        );
        let _ = writeln!(
            out,
            "  Power    {}",
            system.power_label().unwrap_or_else(unknown)
        );
        let _ = writeln!(
            out,
            "  Sound    {}",
            system.audio_output.clone().unwrap_or_else(unknown)
        );
    }

    for note in &snapshot.notes {
        let _ = writeln!(out, "\nNote: {note}");
    }
    out
}

fn network(out: &mut String, n: &Network) {
    let _ = writeln!(
        out,
        "  {} [{}, {}]",
        n.name,
        n.kind.label(),
        n.state.label()
    );
    if n.addresses.is_empty() {
        out.push_str("    No IP address assigned\n");
    }
    for a in n.ipv4().chain(n.ipv6()) {
        let origin = a
            .origin_label()
            .map(|o| format!("  ({o})"))
            .unwrap_or_default();
        let _ = writeln!(out, "    {}  {}{origin}", a.ip, a.mask_label());
    }
    if !n.gateways.is_empty() {
        let _ = writeln!(out, "    Gateway  {}", join(&n.gateways));
    }
    if !n.dns.is_empty() {
        let _ = writeln!(out, "    DNS      {}", join(&n.dns));
    }
    let mut extra = Vec::new();
    if let Some(dhcp) = n.dhcp {
        extra.push(if dhcp { "DHCP on" } else { "DHCP off" }.to_string());
    }
    if let Some(speed) = n.speed_bps {
        extra.push(speed_label(speed));
    }
    if let Some(mac) = &n.mac {
        extra.push(format!("MAC {mac}"));
    }
    if !extra.is_empty() {
        let _ = writeln!(out, "    {}", extra.join(" · "));
    }
}

fn display(out: &mut String, all: &[Display], d: &Display) {
    let mut tags = Vec::new();
    if d.primary == Some(true) {
        tags.push("primary".to_string());
    }
    if let Some(connector) = &d.connector {
        tags.push(connector.clone());
    }
    let tags = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(", "))
    };
    let _ = writeln!(out, "  {}{tags}", d.name);
    let unknown = || "unavailable".to_string();
    let _ = writeln!(
        out,
        "    Desktop  {}",
        d.desktop.map_or_else(unknown, |p| p.to_string())
    );
    let timing = d
        .timing_label()
        .map(|t| format!(" @ {t}"))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "    Signal   {}{timing}",
        d.signal.map_or_else(unknown, |p| p.to_string())
    );
    if let Some(preferred) = d.preferred {
        let rate = d
            .preferred_refresh_rate
            .map(|r| format!(" @ {}", r.label()))
            .unwrap_or_default();
        let _ = writeln!(out, "    Screen prefers {preferred}{rate} (EDID)");
    }
    let mut extra = Vec::new();
    if d.differs() {
        extra.push("signal differs from desktop".to_string());
    }
    if let Some(scaling) = &d.gpu_scaling {
        extra.push(format!("GPU scaling {scaling}"));
    }
    if let Some(rotation) = d.rotation.filter(|r| *r != crate::model::Rotation::None) {
        extra.push(rotation.label().to_string());
    }
    if let Some(scale) = d.os_scale_percent {
        extra.push(format!("OS scale {scale}%"));
    }
    if let Some(hdr) = d.hdr {
        extra.push(if hdr { "HDR on" } else { "HDR off" }.to_string());
    }
    if let Some(bits) = d.bits_per_channel {
        extra.push(format!("{bits}-bit"));
    }
    let duplicates = duplicates_of(all, d);
    if !duplicates.is_empty() {
        extra.push(format!("duplicated with {}", duplicates.join(", ")));
    }
    if !extra.is_empty() {
        let _ = writeln!(out, "    {}", extra.join(" · "));
    }
}

fn join(items: &[std::net::IpAddr]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
