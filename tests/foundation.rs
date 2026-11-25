use stage_info::{
    config::{Config, Tab},
    model::{Address, Display, Pixels},
    platform,
};
use std::net::Ipv4Addr;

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
}

#[test]
fn missing_signal_is_not_inferred_from_desktop() {
    let mut display = Display {
        name: "Test".into(),
        desktop: Some(Pixels(1920, 1080)),
        signal: None,
    };
    assert!(!display.differs());
    display.signal = Some(Pixels(3840, 2160));
    assert!(display.differs());
    display.signal = display.desktop;
    assert!(!display.differs());
    assert!(platform::collect().is_err());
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
    let _ = eframe::egui::Context::default().run(Default::default(), |ctx| app.show(ctx));
}
