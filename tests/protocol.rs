//! Discovery protocol 2 compatibility guarantees, exercised on the documented
//! golden example: missing, unknown or invalid values never reject a machine.
use serde_json::{Value, json};
use stage_info::{
    discovery::wire::{self, Info, Message},
    model::demo,
    report,
};

const INFO: &str = include_str!("../docs/interfaces/examples/stage-info-info-v2.json");
const HELLO: &str = include_str!("../docs/interfaces/examples/stage-info-hello-v2.json");
/// Fields without which a message is not a Stage Info message.
const CORE: [&str; 4] = ["app", "protocol", "id", "type"];

fn golden() -> Value {
    serde_json::from_str(INFO).unwrap()
}

fn decode(value: &Value) -> Result<Info, wire::Rejected> {
    wire::decode_info(&serde_json::to_vec(value).unwrap())
}

/// Every path (object keys and array indexes) in a JSON value, parents first.
fn paths(value: &Value, prefix: &mut Vec<Value>, out: &mut Vec<Vec<Value>>) {
    match value {
        Value::Object(fields) => {
            for (key, child) in fields {
                prefix.push(json!(key));
                out.push(prefix.clone());
                paths(child, prefix, out);
                prefix.pop();
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                prefix.push(json!(index));
                out.push(prefix.clone());
                paths(child, prefix, out);
                prefix.pop();
            }
        }
        _ => {}
    }
}

fn all_paths(value: &Value) -> Vec<Vec<Value>> {
    let mut out = Vec::new();
    paths(value, &mut Vec::new(), &mut out);
    out
}

fn parent_mut<'a>(root: &'a mut Value, path: &[Value]) -> &'a mut Value {
    path[..path.len() - 1]
        .iter()
        .fold(root, |node, step| match step {
            Value::String(key) => &mut node[key.as_str()],
            Value::Number(index) => &mut node[index.as_u64().unwrap() as usize],
            _ => unreachable!(),
        })
}

fn remove(root: &mut Value, path: &[Value]) {
    match (parent_mut(root, path), path.last().unwrap()) {
        (Value::Object(fields), Value::String(key)) => {
            fields.remove(key);
        }
        (Value::Array(items), Value::Number(index)) => {
            items.remove(index.as_u64().unwrap() as usize);
        }
        _ => unreachable!(),
    }
}

fn replace(root: &mut Value, path: &[Value], with: Value) {
    match (parent_mut(root, path), path.last().unwrap()) {
        (parent, Value::String(key)) => parent[key.as_str()] = with,
        (parent, Value::Number(index)) => parent[index.as_u64().unwrap() as usize] = with,
        _ => unreachable!(),
    }
}

fn is_core(path: &[Value]) -> bool {
    path.len() == 1 && CORE.iter().any(|core| path[0] == json!(core))
}

fn under(path: &[Value], section: &str) -> bool {
    path.len() >= 2 && path[0] == json!("snapshot") && path[1] == json!(section)
}

/// The identity always survives, and sections not touched keep every item.
fn assert_survives(info: &Info, path: &[Value], what: &str) {
    assert_eq!(info.identity.id, "3f9a1c0d5e7b2a41", "{what} at {path:?}");
    if path.first() == Some(&json!("snapshot")) && path.len() == 1 {
        return;
    }
    let snapshot = info
        .snapshot
        .as_ref()
        .unwrap_or_else(|| panic!("{what} at {path:?} lost the snapshot"));
    if !under(path, "networks") {
        assert_eq!(snapshot.networks().len(), 4, "{what} at {path:?}");
    }
    if !under(path, "displays") {
        assert_eq!(snapshot.displays().len(), 3, "{what} at {path:?}");
    }
}

#[test]
fn every_optional_field_may_be_missing() {
    let golden = golden();
    for path in all_paths(&golden) {
        let mut value = golden.clone();
        remove(&mut value, &path);
        let decoded = decode(&value);
        if is_core(&path) {
            assert!(decoded.is_err(), "{path:?} is required");
            continue;
        }
        let info = decoded.unwrap_or_else(|e| panic!("removing {path:?}: {e:?}"));
        assert_survives(&info, &path, "removing");
        // A missing field is "unknown", not "not understood". Removing a part of
        // a composite value (a pair, an address's `ip`, a rate's denominator)
        // makes that one value invalid, and only that value is dropped.
        let limit = usize::from(path.len() > 1);
        assert!(info.dropped <= limit, "removing {path:?}: {}", info.dropped);
    }
}

#[test]
fn every_value_may_be_invalid() {
    let golden = golden();
    let garbage = [
        json!(null),
        json!(-1),
        json!(1e300),
        json!(u64::MAX),
        json!(true),
        json!("NaN"),
        json!("x".repeat(10_000)),
        json!([]),
        json!({}),
        json!([[[{"deep": [null, {"x": [1, "2"]}]}]]]),
        Value::Array(vec![json!("spam"); 5_000]),
    ];
    for path in all_paths(&golden) {
        if is_core(&path) {
            continue;
        }
        for bad in &garbage {
            let mut value = golden.clone();
            replace(&mut value, &path, bad.clone());
            let info = decode(&value)
                .unwrap_or_else(|e| panic!("{bad:.40} at {path:?} rejected the message: {e:?}"));
            assert_survives(&info, &path, "garbage");
            // Rendering whatever survived never panics either.
            if let Some(snapshot) = &info.snapshot {
                let _ = report::text(snapshot, &info.identity.role, false);
            }
        }
    }
}

#[test]
fn future_additions_are_ignored_and_everything_known_still_works() {
    let mut value = golden();
    value["minor"] = json!(7);
    value["capabilities"] = json!(["teleport", "future-thing"]);
    value["brand_new_field"] = json!({"nested": [1, 2, 3]});
    let snapshot = &mut value["snapshot"];
    snapshot["applications"] = json!({"status": "ok", "items": [{"id": "x"}]});
    snapshot["weather"] = json!({"status": "sunny"});
    snapshot["networks"]["items"][0]["kind"] = json!("quantum_link");
    snapshot["networks"]["items"][0]["state"] = json!("dormant");
    snapshot["networks"]["items"][0]["addresses"][0]["origin"] = json!("carrier_pigeon");
    snapshot["networks"]["items"][0]["future_field"] = json!(1);
    snapshot["networks"]["items"][0]["addresses"][0]["lease_s"] = json!(3600);
    snapshot["displays"]["items"][0]["refresh_rate"]["exact"] = json!(true);
    snapshot["displays"]["items"][0]["vrr"] = json!(true);
    let info = decode(&value).unwrap();
    assert_eq!(info.identity.minor, 7);
    assert!(info.identity.offers("teleport"));
    assert_eq!(info.dropped, 0, "unknown enum values read as Other/Unknown");
    let snapshot = info.snapshot.unwrap();
    let network = &snapshot.networks()[0];
    assert_eq!(network.kind.label(), "Network adapter");
    assert_eq!(network.state.label(), "State unknown");
    assert_eq!(network.addresses[0].origin_label(), Some("Other"));
    assert_eq!(
        snapshot.displays()[0].timing_label(),
        demo().displays()[0].timing_label()
    );

    // A future section state reads as unavailable for that section only.
    let mut value = golden();
    value["snapshot"]["displays"] = json!({"status": "partial", "items": []});
    let info = decode(&value).unwrap();
    assert_eq!(info.dropped, 1);
    let snapshot = info.snapshot.unwrap();
    assert!(snapshot.displays.is_err());
    assert_eq!(snapshot.networks().len(), 4);

    // Future optional enum values read as unknown and are counted.
    let mut value = golden();
    value["snapshot"]["displays"]["items"][0]["scan_format"] = json!("segmented_frame");
    let info = decode(&value).unwrap();
    assert_eq!(info.dropped, 1);
    assert!(info.snapshot.unwrap().displays()[0].scan_format.is_none());
}

#[test]
fn future_hello_and_message_types() {
    let mut hello: Value = serde_json::from_str(HELLO).unwrap();
    hello["minor"] = json!(3);
    hello["capabilities"] = json!(["new-thing", 5, "BAD CAP"]);
    hello["extra"] = json!([1, 2]);
    let bytes = serde_json::to_vec(&hello).unwrap();
    let Ok(Message::Hello { identity, .. }) = wire::decode_datagram(&bytes) else {
        panic!("future hello must decode");
    };
    assert_eq!(identity.capabilities, vec!["new-thing".to_string()]);
    hello["type"] = json!("status");
    let bytes = serde_json::to_vec(&hello).unwrap();
    assert!(matches!(
        wire::decode_datagram(&bytes),
        Err(wire::Rejected::Invalid(_))
    ));
}

/// A peer that answers every query with a "future minor version" payload is
/// still shown with its identity and details, and the dropped value is noted.
#[test]
fn discovery_reads_a_future_minor_peer_over_loopback() {
    use stage_info::discovery::{Discovery, Identity, Ports};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        time::{Duration, Instant},
    };
    let mut future = golden();
    future["minor"] = json!(9);
    future["snapshot"]["displays"]["items"][0]["scan_format"] = json!("segmented_frame");
    future["snapshot"]["holograms"] = json!({"status": "ok", "items": [1]});
    let mut payload = serde_json::to_vec(&future).unwrap();
    payload.push(b'\n');

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let server_stop = stop.clone();
    let server = std::thread::spawn(move || {
        while !server_stop.load(std::sync::atomic::Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    let mut line = String::new();
                    let mut reader = BufReader::new(&stream);
                    let _ = reader.read_line(&mut line);
                    let mut stream = &stream;
                    let _ = stream.write_all(&payload);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    });
    let free_port = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let a = Discovery::start(
        Identity {
            id: "aaaa".into(),
            name: "TEST-A".into(),
            ..Identity::default()
        },
        &[format!("127.0.0.1:{port}")],
        Ports {
            mdns: vec![],
            beacon: vec![free_port()],
            details: vec![free_port()],
        },
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        {
            let state = a.state();
            if let Some(peer) = state.peers.get("3f9a1c0d5e7b2a41")
                && peer.details.is_some()
            {
                assert_eq!(peer.identity.minor, 9);
                assert_eq!(peer.identity.role, "PowerPoint Main");
                assert_eq!(peer.details_dropped, 1);
                assert_eq!(peer.details.as_ref().unwrap().displays().len(), 3);
                break;
            }
        }
        assert!(Instant::now() < deadline, "future peer never read");
        std::thread::sleep(Duration::from_millis(100));
    }
    a.stop();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    server.join().unwrap();
}

/// A remote launch request travels over TCP, waits for consent at the target,
/// and its outcome can be polled; a machine without the capability refuses.
#[test]
fn remote_launch_request_needs_consent_over_loopback() {
    use stage_info::discovery::{
        Discovery, Identity, Ports, ask,
        requests::{self, Outcome},
    };
    use std::time::{Duration, Instant};
    let free_port = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let details = free_port();
    let target = Discovery::start(
        Identity {
            id: "target".into(),
            name: "TARGET".into(),
            ..Identity::default()
        },
        &[],
        Ports {
            mdns: vec![],
            beacon: vec![free_port()],
            details: vec![details],
        },
    );
    let address: std::net::SocketAddr = format!("127.0.0.1:{details}").parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while target.local().port != details {
        assert!(Instant::now() < deadline, "details server never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let requester = Identity {
        name: "REQ".into(),
        role: "Timer".into(),
        ..Identity::default()
    };
    let send = |id: &str| {
        let line = requests::app_launch_line(id, "powerpoint-video-monitor", true, &requester);
        Outcome::from_reply(&ask(&[address], &line).unwrap())
    };
    // Off by default: refused without bothering anyone.
    assert!(send("r1").label().contains("turned off"));
    assert!(target.state().inbox.pending.is_none());

    target.set_capabilities(vec![requests::APP_LAUNCH.into()]);
    // Only applications the target lists as launchable are accepted.
    assert!(send("r0").label().contains("may not be started"));
    target.set_snapshot(&stage_info::model::Snapshot {
        launchable: stage_info::model::demo().launchable,
        ..stage_info::model::Snapshot::default()
    });
    assert_eq!(send("r2"), Outcome::WaitingConsent);
    let question = target.state().inbox.pending.as_ref().unwrap().question();
    assert!(question.starts_with("Timer (REQ, 127.0.0.1)"), "{question}");
    assert!(send("r3").label().contains("another request"));
    let accepted = target.state().inbox.decide(true).unwrap();
    target
        .state()
        .inbox
        .set(&accepted.id, Outcome::Done("started".into()));
    let poll =
        |id: &str| Outcome::from_reply(&ask(&[address], &requests::status_query_line(id)).unwrap());
    assert_eq!(poll("r2"), Outcome::Done("started".into()));
    assert!(matches!(poll("never"), Outcome::Unknown(_)));
    // Unknown request types get a structured answer.
    let future = stage_info::discovery::wire::request_line("teleport", serde_json::Map::new());
    assert!(
        Outcome::from_reply(&ask(&[address], &future).unwrap())
            .label()
            .contains("does not support")
    );
    target.stop();
}

/// An IP change request waits for consent, and only a confirmation that
/// reaches the target over the new address counts.
#[test]
fn ipv4_change_confirmation_must_arrive_over_the_new_address() {
    use stage_info::{
        discovery::{
            Discovery, Identity, Ports, ask,
            requests::{self, Outcome},
        },
        platform::net_change::{self, parse_form},
    };
    use std::{
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    let free_port = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let details = free_port();
    let target = Discovery::start(
        Identity {
            id: "target".into(),
            name: "TARGET".into(),
            ..Identity::default()
        },
        &[],
        Ports {
            mdns: vec![],
            beacon: vec![free_port()],
            details: vec![details],
        },
    );
    target.set_snapshot(&demo());
    let deadline = Instant::now() + Duration::from_secs(10);
    while target.local().port != details {
        assert!(Instant::now() < deadline, "details server never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let old: std::net::SocketAddr = format!("127.0.0.1:{details}").parse().unwrap();
    let requester = Identity {
        name: "REQ".into(),
        ..Identity::default()
    };
    let adapter = demo().networks()[0].name.clone();
    let settings = parse_form(false, "10.0.0.12", "24", "", "").unwrap();
    let send = |id: &str| {
        let line = requests::ipv4_change_line(id, 12, &adapter, &settings, &requester);
        Outcome::from_reply(&ask(&[old], &line).unwrap())
    };
    assert!(send("r1").label().contains("not allowed"));
    target.set_capabilities(vec![net_change::CAPABILITY.into()]);
    assert_eq!(send("r2"), Outcome::WaitingConsent);
    assert!(target.state().inbox.decide(true).is_some());
    // The "new address" in this test is 127.0.0.2 (loopback /8).
    let flag = target.expect_ipv4_confirm("r2", "127.0.0.2".parse().unwrap());
    let confirm = requests::ipv4_confirm_line("r2");
    ask(&[old], &confirm).unwrap();
    assert!(
        !flag.load(Ordering::Relaxed),
        "the old address does not count"
    );
    let new: std::net::SocketAddr = format!("127.0.0.2:{details}").parse().unwrap();
    if ask(&[new], &confirm).is_ok() {
        assert!(flag.load(Ordering::Relaxed));
    }
    let wrong = requests::ipv4_confirm_line("other");
    let _ = ask(&[new], &wrong);
    target.stop();
}
