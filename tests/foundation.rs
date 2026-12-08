use stage_info::{
    config::{Config, Tab},
    model::{
        AdapterKind, Address, AddressOrigin, Display, LinkState, Network, Pixels, RefreshRate,
        Rotation, ScanFormat, Snapshot, demo, mac_label, speed_label,
    },
    report,
};
use std::net::{Ipv4Addr, Ipv6Addr};

#[test]
fn masks_cover_boundaries_and_reject_invalid_prefix() {
    for (prefix, expected) in [
        (0, "0.0.0.0 /0"),
        (24, "255.255.255.0 /24"),
        (32, "255.255.255.255 /32"),
    ] {
        assert_eq!(
            Address::new(Ipv4Addr::LOCALHOST, prefix)
                .unwrap()
                .mask_label(),
            expected
        );
    }
    assert!(Address::new(Ipv4Addr::LOCALHOST, 33).is_err());
    let v6 = Address::new(Ipv6Addr::LOCALHOST, 64).unwrap();
    assert_eq!(v6.mask_label(), "/64");
    assert!(Address::new(Ipv6Addr::LOCALHOST, 128).is_ok());
    assert!(Address::new(Ipv6Addr::LOCALHOST, 129).is_err());
}

#[test]
fn link_local_and_self_assigned_detection() {
    let apipa = Address::new(Ipv4Addr::new(169, 254, 1, 2), 16).unwrap();
    let fe80 = Address::new("fe80::1".parse::<Ipv6Addr>().unwrap(), 64).unwrap();
    let routable = Address::new(Ipv4Addr::new(10, 0, 0, 2), 24).unwrap();
    assert!(apipa.is_link_local() && fe80.is_link_local() && !routable.is_link_local());

    let mut network = Network::new("Ethernet", AdapterKind::Ethernet, LinkState::Up);
    assert!(
        !network.only_self_assigned_ipv4(),
        "no address is not self-assigned"
    );
    assert_eq!(
        apipa
            .clone()
            .with_origin(Some(AddressOrigin::LinkLocal))
            .origin_label(),
        Some("Self-assigned")
    );
    assert_eq!(
        fe80.clone()
            .with_origin(Some(AddressOrigin::LinkLocal))
            .origin_label(),
        Some("Link-local")
    );
    assert_eq!(routable.origin_label(), None);
    network.addresses = vec![apipa.clone(), fe80];
    assert!(network.only_self_assigned_ipv4());
    network.addresses.push(routable);
    assert!(!network.only_self_assigned_ipv4());
    assert_eq!(network.ipv4().count(), 2);
    assert_eq!(network.ipv6().count(), 1);

    assert!(network.is_prominent());
    network.state = LinkState::Down;
    assert!(!network.is_prominent());
    network.state = LinkState::Unknown;
    network.kind = AdapterKind::Virtual;
    assert!(!network.is_prominent());
}

#[test]
fn human_labels_for_speed_and_hardware_addresses() {
    assert_eq!(speed_label(1_000_000_000), "1 Gbit/s");
    assert_eq!(speed_label(2_500_000_000), "2.5 Gbit/s");
    assert_eq!(speed_label(866_700_000), "866.7 Mbit/s");
    assert_eq!(speed_label(100_000_000), "100 Mbit/s");
    assert_eq!(speed_label(9_600), "9.6 kbit/s");
    assert_eq!(
        mac_label(&[0, 0x1b, 0x2c, 0, 0, 0xff]).as_deref(),
        Some("00:1B:2C:00:00:FF")
    );
    assert_eq!(mac_label(&[0; 6]), None);
    assert_eq!(mac_label(&[]), None);
}

#[test]
fn missing_signal_is_not_inferred_from_desktop() {
    let mut display = Display {
        name: "Test".into(),
        desktop: Some(Pixels(1920, 1080)),
        signal: None,
        ..Display::default()
    };
    assert!(!display.differs());
    assert!(!display.matches());
    display.signal = Some(Pixels(3840, 2160));
    assert!(display.differs());
    display.signal = display.desktop;
    assert!(!display.differs());
    assert!(display.matches());

    // A portrait desktop on a landscape signal is rotation, not a size change.
    display.desktop = Some(Pixels(1080, 1920));
    assert!(display.differs());
    display.rotation = Some(Rotation::Cw90);
    assert!(!display.differs() && display.matches());
    display.rotation = Some(Rotation::Cw180);
    assert!(display.differs());
}

#[test]
fn text_summary_lists_every_section_and_labels_demo() {
    let text = report::text(&demo(), true);
    assert!(text.starts_with("DEMO DATA"));
    for expected in [
        "EXAMPLE-PLAYBACK-1",
        "NETWORK",
        "192.0.2.10  255.255.255.0 /24  (Manual)",
        "2001:db8:0:1::10  /64  (Router advertisement)",
        "169.254.20.7  255.255.0.0 /16  (Self-assigned)",
        "Gateway  192.0.2.1",
        "DNS      192.0.2.53",
        "DHCP off · 1 Gbit/s · MAC 00:00:5E:00:53:01",
        "No IP address assigned",
        "DISPLAYS",
        "[primary, DisplayPort]",
        "Signal   3840 × 2160 @ 59.94 Hz · Progressive",
        "signal differs from desktop · GPU scaling Stretched",
        "OS scale 125%",
        "duplicated with Display 3",
        "Signal   unavailable",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }

    let failed = Snapshot {
        computer: None,
        networks: Err("adapters unavailable".into()),
        displays: Ok(vec![]),
        notes: vec!["a note".into()],
    };
    let text = report::text(&failed, false);
    assert!(!text.contains("DEMO DATA"));
    assert!(text.contains("unknown computer"));
    assert!(text.contains("Unavailable: adapters unavailable"));
    assert!(text.contains("No active displays found"));
    assert!(text.contains("Note: a note"));
    let empty = Snapshot {
        displays: Err("no session".into()),
        ..Snapshot::default()
    };
    let text = report::text(&empty, false);
    assert!(text.contains("No network adapters found") && text.contains("Unavailable: no session"));
}

#[test]
fn live_collection_reports_each_section_independently() {
    let snapshot = stage_info::platform::collect();
    // Whatever the host provides, a section is either data or an explanation.
    if let Err(error) = &snapshot.networks {
        assert!(!error.is_empty());
    }
    if let Err(error) = &snapshot.displays {
        assert!(!error.is_empty());
    }
    assert!(!report::text(&snapshot, false).is_empty());
}

#[test]
fn signal_timing_preserves_fractional_rates_and_scan_format() {
    assert_eq!(RefreshRate::new(60, 1).unwrap().label(), "60 Hz");
    assert_eq!(RefreshRate::new(60_000, 1_001).unwrap().label(), "59.94 Hz");
    assert_eq!(RefreshRate::new(24_000, 1_001).unwrap().label(), "23.98 Hz");
    assert!(RefreshRate::new(0, 1).is_err());
    assert!(RefreshRate::new(60, 0).is_err());
    assert_eq!(ScanFormat::Progressive.label(), "Progressive");
    assert_eq!(
        ScanFormat::InterlacedUpperFirst.label(),
        "Interlaced · upper field first"
    );
    assert_eq!(
        ScanFormat::InterlacedLowerFirst.label(),
        "Interlaced · lower field first"
    );
    assert_eq!(ScanFormat::Interlaced.label(), "Interlaced");
}

#[test]
fn versioned_config_contract() {
    let example = include_str!("../../../docs/interfaces/examples/stage-info-v1.json");
    let config = Config::parse(example).unwrap();
    assert_eq!(config.start_tab, Tab::Overview);
    assert_eq!(
        Config::parse(&serde_json::to_string(&config).unwrap())
            .unwrap()
            .start_tab,
        config.start_tab
    );
    assert!(
        Config::parse(r#"{"version":2,"new_field":true}"#)
            .unwrap_err()
            .contains("Unsupported config version 2")
    );
    for invalid in [
        "{}",
        r#"{"version":1,"start_tab":"bad"}"#,
        r#"{"version":1,"typo":true}"#,
        "{",
    ] {
        assert!(Config::parse(invalid).is_err());
    }
    assert_eq!(
        Config::parse(r#"{"version":1}"#).unwrap().start_tab,
        Tab::Overview
    );
    let missing = std::env::temp_dir()
        .join(format!("stage-info-missing-{}", std::process::id()))
        .join("config.json");
    assert!(Config::load(&missing, false).is_ok());
    assert!(Config::load(&missing, true).is_err());
}

#[cfg(feature = "desktop")]
#[test]
fn gui_renders_demo_unavailable_and_config_error_states() {
    for demo in [false, true] {
        for tab in [Tab::Overview, Tab::Network, Tab::Displays] {
            for size in [[420.0, 360.0], [780.0, 640.0]] {
                let mut app = stage_info::gui::App::new(
                    Ok(Config {
                        version: 1,
                        start_tab: tab,
                    }),
                    demo,
                );
                let ctx = eframe::egui::Context::default();
                let input = eframe::egui::RawInput {
                    screen_rect: Some(eframe::egui::Rect::from_min_size(
                        eframe::egui::Pos2::ZERO,
                        size.into(),
                    )),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| app.show(ctx));
                assert!(!output.shapes.is_empty());
            }
        }
    }
    let mut app = stage_info::gui::App::new(Err("Invalid preferences".into()), false);
    let ctx = eframe::egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.show(ctx));
    // The live reading arrives from the worker thread without blocking rendering.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.is_refreshing() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = ctx.run(Default::default(), |ctx| app.show(ctx));
    }
    assert!(!app.is_refreshing(), "live collection finished");
}
