use stage_info::{
    config::{Config, Tab, clean_role},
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
    let text = report::text(&demo(), "PowerPoint Main", true);
    assert!(text.starts_with("DEMO DATA"));
    for expected in [
        "EXAMPLE-PLAYBACK-1\nRole: PowerPoint Main\n",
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
        applications: Err("not detected".into()),
        notes: vec!["a note".into()],
        launchable: vec![],
        system: None,
    };
    let text = report::text(&failed, "", false);
    assert!(!text.contains("Role:"));
    assert!(!text.contains("DEMO DATA"));
    assert!(text.contains("unknown computer"));
    assert!(text.contains("Unavailable: adapters unavailable"));
    assert!(text.contains("No active displays found"));
    assert!(text.contains("Note: a note"));
    let empty = Snapshot {
        displays: Err("no session".into()),
        ..Snapshot::default()
    };
    let text = report::text(&empty, "", false);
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
    assert!(!report::text(&snapshot, "", false).is_empty());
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
    // v1 files migrate: the start tab is kept, new fields take their defaults.
    let example = include_str!("../docs/interfaces/examples/stage-info-v1.json");
    let config = Config::parse(example).unwrap();
    assert_eq!(config.start_tab, Tab::Overview);
    assert_eq!(config.version, 5);
    assert_eq!(config.role, "");
    assert!(config.sharing);
    assert!(config.manual_peers.is_empty());

    // v2 files migrate unchanged, without recent roles.
    let example = include_str!("../docs/interfaces/examples/stage-info-v2.json");
    let config = Config::parse(example).unwrap();
    assert_eq!(
        (config.version, config.role.as_str()),
        (5, "PowerPoint Main")
    );
    assert!(config.recent_roles.is_empty());
    assert!(Config::parse(r#"{"version":2,"recent_roles":["A"]}"#).is_err());

    let example = include_str!("../docs/interfaces/examples/stage-info-v3.json");
    let config = Config::parse(example).unwrap();
    assert_eq!(config.recent_roles, ["PowerPoint Main", "PC Video 1"]);
    assert_eq!(config.role, "PowerPoint Main");
    assert_eq!(config.manual_peers, ["192.0.2.21", "198.51.100.7:47475"]);
    assert_eq!(
        Config::parse(&serde_json::to_string(&config).unwrap()).unwrap(),
        config
    );
    // v3 files migrate unchanged, without applications.
    assert!(config.applications.is_empty());
    assert!(Config::parse(r#"{"version":3,"applications":[]}"#).is_err());
    assert!(Config::parse(r#"{"version":2,"applications":[]}"#).is_err());

    let example = include_str!("../docs/interfaces/examples/stage-info-v4.json");
    let config = Config::parse(example).unwrap();
    assert_eq!(config.applications.len(), 4);
    assert!(config.allow_remote_launch);
    let specs = stage_info::platform::apps::specs(&config.applications);
    let find = |id: &str| specs.iter().find(|s| s.id == id).unwrap();
    assert!(!find("zoom").monitor);
    assert!(find("vlc").launchable);
    assert_eq!(find("custom-millumin").name, "Millumin");
    assert_eq!(find("custom-millumin").windows, ["Millumin.exe"]);
    assert_eq!(
        Config::parse(&serde_json::to_string(&config).unwrap()).unwrap(),
        config
    );
    for invalid in [
        r#"{"version":4,"applications":[{"id":"Bad Id"}]}"#,
        r#"{"version":4,"applications":[{"id":"vlc","name":"Renamed"}]}"#,
        r#"{"version":4,"applications":[{"id":"custom-x","process":"x.exe"}]}"#,
        r#"{"version":4,"applications":[{"id":"custom-x","name":"X"}]}"#,
        r#"{"version":4,"applications":[{"id":"vlc"},{"id":"vlc"}]}"#,
        r#"{"version":4,"applications":[{"id":"vlc","typo":true}]}"#,
        r#"{"version":4,"applications":[{"id":"vlc","path":""}]}"#,
    ] {
        assert!(Config::parse(invalid).is_err(), "{invalid}");
    }
    assert_eq!(
        Config::parse(r#"{"version":4,"start_tab":"computer"}"#)
            .unwrap()
            .start_tab,
        Tab::Computer
    );
    assert!(Config::parse(r#"{"version":3,"start_tab":"computer"}"#).is_err());
    // v4 files migrate unchanged, without automatic acceptance.
    let config = Config::parse(include_str!(
        "../docs/interfaces/examples/stage-info-v4.json"
    ))
    .unwrap();
    assert!(!config.auto_accepts("powerpoint-video-monitor"));
    for too_old in [
        r#"{"version":4,"auto_accept_remote_launch":false}"#,
        r#"{"version":4,"applications":[{"id":"vlc","auto_accept":true}]}"#,
        r#"{"version":3,"auto_accept_remote_launch":true}"#,
    ] {
        assert!(
            Config::parse(too_old)
                .unwrap_err()
                .contains("needs config version 5"),
            "{too_old}"
        );
    }
    let example = include_str!("../docs/interfaces/examples/stage-info-v5.json");
    let config = Config::parse(example).unwrap();
    assert!(!config.auto_accept_remote_launch);
    assert!(config.auto_accepts("powerpoint-video-monitor"));
    assert!(!config.auto_accepts("vlc"));
    let specs = stage_info::platform::apps::specs(&config.applications);
    assert!(
        specs
            .iter()
            .any(|s| s.id == "powerpoint-video-monitor" && s.auto_accept)
    );
    let saved = serde_json::to_string_pretty(&config).unwrap() + "\n";
    assert_eq!(saved, example, "the example is what Stage Info writes");
    let mut every = config.clone();
    every.auto_accept_remote_launch = true;
    assert!(every.auto_accepts("vlc"));
    every.allow_remote_launch = false;
    assert!(!every.auto_accepts("powerpoint-video-monitor"));
    assert!(
        Config::parse(r#"{"version":6,"new_field":true}"#)
            .unwrap_err()
            .contains("Unsupported config version 6")
    );
    assert_eq!(
        Config::parse(r#"{"version":2,"role":"  Timer \t"}"#)
            .unwrap()
            .role,
        "Timer"
    );
    assert!(
        !Config::parse(r#"{"version":2,"sharing":false}"#)
            .unwrap()
            .sharing
    );
    for invalid in [
        "{}",
        r#"{"version":1,"start_tab":"bad"}"#,
        r#"{"version":1,"typo":true}"#,
        r#"{"version":1,"role":"Timer"}"#,
        r#"{"version":1,"start_tab":"machines"}"#,
        r#"{"version":2,"typo":true}"#,
        r#"{"version":2,"manual_peers":["not an ip"]}"#,
        r#"{"version":2,"sharing":"yes"}"#,
        r#"{"version":3,"recent_roles":"Timer"}"#,
        "{",
    ] {
        assert!(Config::parse(invalid).is_err(), "{invalid}");
    }
    let too_many = format!(
        r#"{{"version":3,"recent_roles":[{}]}}"#,
        vec!["\"R\""; 13].join(",")
    );
    assert!(Config::parse(&too_many).is_err());
    let long_recent = format!(r#"{{"version":3,"recent_roles":["{}"]}}"#, "R".repeat(49));
    assert!(Config::parse(&long_recent).is_err());
    // Recent roles are cleaned and de-duplicated, most recent first.
    let mut config =
        Config::parse(r#"{"version":3,"recent_roles":[" Timer ","timer","A"]}"#).unwrap();
    assert_eq!(config.recent_roles, ["Timer", "A"]);
    config.remember_role("A");
    config.remember_role("  ");
    assert_eq!(config.recent_roles, ["A", "Timer"]);
    config.forget_role("timer");
    assert_eq!(config.recent_roles, ["A"]);
    for i in 0..20 {
        config.remember_role(&format!("Role {i}"));
    }
    assert_eq!(
        config.recent_roles.len(),
        stage_info::config::RECENT_ROLES_MAX
    );
    assert_eq!(config.recent_roles[0], "Role 19");
    let long_role = format!(r#"{{"version":2,"role":"{}"}}"#, "R".repeat(49));
    assert!(Config::parse(&long_role).is_err());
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

#[test]
fn explicit_saves_write_version_5_and_replace_atomically() {
    let dir = std::env::temp_dir().join(format!("stage-info-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("stage-info.json");
    std::fs::write(&path, r#"{"version":1,"start_tab":"displays"}"#).unwrap();
    let mut config = Config::load(&path, true).unwrap();
    config.role = "PC Video 1".into();
    config.manual_peers.push("10.0.0.9".into());
    config.save(&path).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"version\": 5") && saved.contains("PC Video 1"));
    let reloaded = Config::load(&path, true).unwrap();
    assert_eq!(reloaded.start_tab, Tab::Displays);
    assert_eq!(reloaded, config);
    assert!(!dir.join("stage-info.json.tmp").exists());
    let unwritable = dir.join("missing-folder").join("stage-info.json");
    assert!(
        config
            .save(&unwritable)
            .unwrap_err()
            .contains("Cannot save")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clean_role_trims_bounds_and_strips_control_characters() {
    assert_eq!(clean_role("  Timer\n"), "Timer");
    assert_eq!(clean_role("Video\u{7} 1"), "Video 1");
    assert_eq!(clean_role(&"x".repeat(100)).chars().count(), 48);
    assert_eq!(clean_role("   "), "");
}

/// Two discovery services in one process, on private ports, find each other
/// through a manually added address and exchange full details over TCP.
#[test]
fn discovery_peers_exchange_details_over_loopback() {
    use stage_info::discovery::{Channel, Discovery, Identity, PeerStatus, Ports};
    use std::time::{Duration, Instant};
    let free_port = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let ports = |details: u16| Ports {
        mdns: vec![],
        beacon: vec![free_port()],
        details: vec![details],
    };
    let identity = |id: &str, role: &str| Identity {
        id: id.into(),
        name: format!("TEST-{id}"),
        role: role.into(),
        version: "test".into(),
        os: "test".into(),
        port: 0,
        addresses: vec![],
        ..Identity::default()
    };
    let b_port = free_port();
    let b = Discovery::start(identity("bbbb", "Timer"), &[], ports(b_port));
    b.set_snapshot(&demo());
    let a = Discovery::start(
        identity("aaaa", "PowerPoint Main"),
        &[format!("127.0.0.1:{b_port}")],
        ports(free_port()),
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        {
            let state = a.state();
            if let Some(peer) = state.peers.get("bbbb")
                && peer.details.is_some()
            {
                assert_eq!(peer.identity.role, "Timer");
                assert_eq!(peer.status(Instant::now()), PeerStatus::Online);
                assert!(peer.heard.contains_key(&Channel::Direct));
                assert_eq!(
                    peer.details.as_ref().unwrap().computer.as_deref(),
                    Some("EXAMPLE-PLAYBACK-1")
                );
                assert_eq!(state.manual[0].peer_id.as_deref(), Some("bbbb"));
                break;
            }
        }
        assert!(Instant::now() < deadline, "peer details never arrived");
        std::thread::sleep(Duration::from_millis(100));
    }
    b.set_role("Timer 2");
    assert!(a.add_manual("127.0.0.1:1").is_ok());
    assert!(a.add_manual("127.0.0.1:1").is_err(), "duplicates refused");
    assert!(a.add_manual("nonsense").is_err());
    a.remove_manual("127.0.0.1:1");
    a.set_viewing(Some("bbbb"));
    a.forget("bbbb");
    assert!(!a.state().peers.contains_key("bbbb"));
    a.stop();
    b.stop();
}

#[cfg(feature = "desktop")]
#[test]
fn gui_renders_demo_unavailable_and_config_error_states() {
    for demo in [false, true] {
        for tab in [Tab::Overview, Tab::Network, Tab::Displays, Tab::Machines] {
            for size in [[420.0, 360.0], [780.0, 640.0]] {
                let mut app = stage_info::gui::App::new(
                    Ok(Config {
                        start_tab: tab,
                        sharing: false,
                        ..Config::default()
                    }),
                    None,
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
    let mut app = stage_info::gui::App::new(Err("Invalid preferences".into()), None, true);
    let ctx = eframe::egui::Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.show(ctx));
    // Sharing stays off in tests so nothing is announced on the build network.
    let mut app = stage_info::gui::App::new(
        Ok(Config {
            sharing: false,
            ..Config::default()
        }),
        None,
        false,
    );
    let _ = ctx.run(Default::default(), |ctx| app.show(ctx));
    // The live reading arrives from the worker thread without blocking rendering.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while app.is_refreshing() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = ctx.run(Default::default(), |ctx| app.show(ctx));
    }
    assert!(!app.is_refreshing(), "live collection finished");
}

/// Automatic discovery through mDNS between two instances on this host. Needs
/// host multicast, so it is opt-in: `cargo test -- --ignored`. UDP broadcast
/// cannot be checked on one host (many systems do not deliver a host's own
/// broadcasts back to it); it needs two machines.
#[test]
#[ignore = "needs host multicast"]
fn discovery_finds_peers_automatically_by_mdns() {
    use stage_info::discovery::{Channel, Discovery, Identity, Ports};
    use std::time::{Duration, Instant};
    let free_port = || {
        std::net::UdpSocket::bind("0.0.0.0:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let shared = Ports {
        mdns: vec![free_port()],
        beacon: vec![free_port()],
        details: vec![],
    };
    let identity = |id: &str, role: &str| Identity {
        id: id.into(),
        name: format!("AUTO-{id}"),
        role: role.into(),
        version: "test".into(),
        os: "test".into(),
        port: 0,
        addresses: vec![],
        ..Identity::default()
    };
    let a = Discovery::start(identity("aaaa", "Video"), &[], shared.clone());
    let b = Discovery::start(identity("bbbb", "Timer"), &[], shared);
    a.set_snapshot(&demo());
    b.set_snapshot(&demo());
    let deadline = Instant::now() + Duration::from_secs(25);
    let mut channels = Default::default();
    while Instant::now() < deadline {
        if let Some(peer) = a.state().peers.get("bbbb") {
            channels = peer.heard.keys().copied().collect::<Vec<_>>();
            if channels.contains(&Channel::Mdns) {
                assert_eq!(peer.identity.role, "Timer");
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let health = format!("{:?}", a.state().health);
    a.stop();
    b.stop();
    assert!(
        channels.contains(&Channel::Mdns),
        "heard via {channels:?}; health {health}"
    );
}

/// The documented protocol examples decode, and a peer's snapshot round-trips.
/// Protocol 1 examples produce a clear incompatibility, never a crash.
#[test]
fn documented_discovery_examples_decode() {
    use stage_info::discovery::wire::{self, Message, Rejected};
    let hello = include_str!("../docs/interfaces/examples/stage-info-hello-v2.json");
    let compact =
        serde_json::to_vec(&serde_json::from_str::<serde_json::Value>(hello).unwrap()).unwrap();
    let Ok(Message::Hello { identity, .. }) = wire::decode_datagram(&compact) else {
        panic!("hello example must decode");
    };
    assert_eq!(identity.role, "PowerPoint Main");
    assert_eq!(identity.port, 47474);

    let info = include_str!("../docs/interfaces/examples/stage-info-info-v2.json");
    let decoded = wire::decode_info(info.as_bytes()).unwrap();
    assert_eq!(decoded.identity, identity);
    assert_eq!(decoded.dropped, 0);
    let snapshot = decoded.snapshot.unwrap();
    assert_eq!(
        report::text(&snapshot, "", false),
        report::text(&demo(), "", false)
    );
    // Our own encoding of the example data matches the documented example.
    let ours: serde_json::Value =
        serde_json::from_slice(&wire::encode_info(&identity, Some(&demo()))).unwrap();
    assert_eq!(
        ours,
        serde_json::from_str::<serde_json::Value>(info).unwrap()
    );

    for old in [
        include_str!("../docs/interfaces/examples/stage-info-hello-v1.json"),
        include_str!("../docs/interfaces/examples/stage-info-info-v1.json"),
    ] {
        let expected = Err(Rejected::Incompatible {
            name: "EXAMPLE-PLAYBACK-1".into(),
            protocol: 1,
        });
        let compact =
            serde_json::to_vec(&serde_json::from_str::<serde_json::Value>(old).unwrap()).unwrap();
        if compact.len() <= wire::MAX_DATAGRAM {
            assert_eq!(wire::decode_datagram(&compact).map(|_| ()), expected);
        }
        assert_eq!(wire::decode_info(old.as_bytes()).map(|_| ()), expected);
    }
}
