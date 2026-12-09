//! Requests from other machines that change something here, each needing
//! local consent: one waits at a time, they are rate-limited, refused on
//! timeout, and their outcome can be polled by the requester.
//!
//! Discovery has no authentication: anyone on the LAN can send a request, so
//! nothing is ever done without someone at this computer accepting it.
//! Wire format: `docs/interfaces/stage-info.md` ("Requests").
use super::wire;
use serde_json::{Map, Value};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    time::{Duration, Instant},
};

/// Capability offered when remote launch is enabled here.
pub const APP_LAUNCH: &str = "app-launch";
/// How long the consent dialog waits before refusing.
pub const CONSENT_TIMEOUT: Duration = Duration::from_secs(30);
/// Consent timeout for network changes: someone may need to walk to the machine.
pub const IPV4_CONSENT_TIMEOUT: Duration = Duration::from_secs(60);
/// Minimum time between two accepted-for-consent requests.
pub const MIN_INTERVAL: Duration = Duration::from_secs(5);
const MAX_OUTCOMES: usize = 16;

/// Where a request stands, as reported to the requester.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    WaitingConsent,
    /// Accepted here; work in progress, with a short description.
    Working(String),
    Done(String),
    Refused(String),
    Failed(String),
    /// The target does not know this request id (or a state from a newer version).
    Unknown(String),
}

impl Outcome {
    pub fn finished(&self) -> bool {
        matches!(
            self,
            Self::Done(_) | Self::Refused(_) | Self::Failed(_) | Self::Unknown(_)
        )
    }

    fn wire(&self) -> (&'static str, &str) {
        match self {
            Self::WaitingConsent => ("waiting_consent", ""),
            Self::Working(d) => ("working", d),
            Self::Done(d) => ("done", d),
            Self::Refused(d) => ("refused", d),
            Self::Failed(d) => ("failed", d),
            Self::Unknown(d) => ("unknown", d),
        }
    }

    /// Read a `request-status` reply; anything not understood is `Unknown`.
    pub fn from_reply(reply: &Value) -> Self {
        let detail =
            crate::tolerant::clean(reply.get("detail").and_then(Value::as_str).unwrap_or(""));
        if reply.get("type").and_then(Value::as_str) == Some("unsupported") {
            return Self::Refused("that machine does not support this request".into());
        }
        match reply.get("state").and_then(Value::as_str) {
            Some("waiting_consent") => Self::WaitingConsent,
            Some("working") => Self::Working(detail),
            Some("done") => Self::Done(detail),
            Some("refused") => Self::Refused(detail),
            Some("failed") => Self::Failed(detail),
            _ => Self::Unknown(if detail.is_empty() {
                "unknown request".into()
            } else {
                detail
            }),
        }
    }

    /// Text for the requester's window.
    pub fn label(&self) -> String {
        match self {
            Self::WaitingConsent => "Waiting for someone at that computer to accept…".into(),
            Self::Working(d) | Self::Done(d) => d.clone(),
            Self::Refused(d) => format!("Refused: {d}"),
            Self::Failed(d) => format!("Failed: {d}"),
            Self::Unknown(d) => format!("No answer about the request: {d}"),
        }
    }
}

/// What a request asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Launch, or (when `relaunch`) close and start again, an application
    /// this computer allows (`name` is its name here).
    AppLaunch {
        app: String,
        name: String,
        relaunch: bool,
    },
    /// Change the IPv4 settings of the adapter with this index and name.
    Ipv4Change {
        if_index: u32,
        adapter: String,
        settings: crate::platform::net_change::Ipv4Settings,
    },
}

impl Action {
    /// How long the consent dialog waits.
    pub fn timeout(&self) -> Duration {
        match self {
            Self::AppLaunch { .. } => CONSENT_TIMEOUT,
            Self::Ipv4Change { .. } => IPV4_CONSENT_TIMEOUT,
        }
    }
}

/// A request waiting for local consent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming {
    pub id: String,
    pub action: Action,
    /// Requester as it describes itself (unverified) and its address.
    pub from: String,
    pub received: Instant,
}

impl Incoming {
    /// The question shown in the consent dialog.
    pub fn question(&self) -> String {
        match &self.action {
            Action::AppLaunch { name, relaunch, .. } => {
                if *relaunch {
                    format!(
                        "{} asks to close and restart {name} on this computer.",
                        self.from
                    )
                } else {
                    format!("{} asks to start {name} on this computer.", self.from)
                }
            }
            Action::Ipv4Change {
                adapter, settings, ..
            } => format!(
                "{} asks to change {adapter} to {}. If the change is not confirmed over the new address within {} s, it is undone.",
                self.from,
                settings.label(),
                crate::platform::net_change::CONFIRM_WINDOW.as_secs()
            ),
        }
    }

    pub fn seconds_left(&self, now: Instant) -> u64 {
        self.action
            .timeout()
            .saturating_sub(now.saturating_duration_since(self.received))
            .as_secs()
    }
}

#[derive(Debug, Default)]
pub struct Inbox {
    pub pending: Option<Incoming>,
    outcomes: VecDeque<(String, Outcome)>,
    last: Option<Instant>,
}

impl Inbox {
    /// Queue a request for consent, or refuse it at once.
    pub fn receive(&mut self, request: Incoming, now: Instant) -> Outcome {
        self.expire(now);
        let outcome = if self.pending.is_some() {
            Outcome::Refused("another request is waiting for an answer there".into())
        } else if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < MIN_INTERVAL)
        {
            Outcome::Refused("too many requests; try again in a few seconds".into())
        } else {
            self.last = Some(now);
            self.pending = Some(request.clone());
            Outcome::WaitingConsent
        };
        self.set(&request.id, outcome.clone());
        outcome
    }

    /// Refuse a request nobody answered in time.
    pub fn expire(&mut self, now: Instant) {
        if let Some(pending) = &self.pending
            && now.saturating_duration_since(pending.received) >= pending.action.timeout()
        {
            let id = pending.id.clone();
            self.pending = None;
            self.set(&id, Outcome::Refused("nobody accepted it in time".into()));
        }
    }

    /// The local answer to the waiting request; returns it when accepted.
    pub fn decide(&mut self, accept: bool) -> Option<Incoming> {
        let pending = self.pending.take()?;
        if accept {
            self.set(&pending.id, Outcome::Working("Accepted".into()));
            Some(pending)
        } else {
            self.set(
                &pending.id,
                Outcome::Refused("refused at that computer".into()),
            );
            None
        }
    }

    pub fn set(&mut self, id: &str, outcome: Outcome) {
        self.outcomes.retain(|(known, _)| known != id);
        self.outcomes.push_back((id.to_string(), outcome));
        while self.outcomes.len() > MAX_OUTCOMES {
            self.outcomes.pop_front();
        }
    }

    pub fn status(&self, id: &str) -> Outcome {
        self.outcomes
            .iter()
            .find(|(known, _)| known == id)
            .map_or_else(
                || Outcome::Unknown("unknown request".into()),
                |(_, o)| o.clone(),
            )
    }
}

fn text(body: &Value, key: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .map(|t| t.chars().filter(|c| !c.is_control()).take(64).collect())
        .unwrap_or_default()
}

/// Request ids: the same rules as capability names.
fn request_id(body: &Value) -> Option<String> {
    let id = text(body, "request_id");
    wire::is_capability(&id).then_some(id)
}

fn requester(body: &Value, from: SocketAddr) -> String {
    let name = text(body, "from_name");
    let role = crate::config::clean_role(&text(body, "from_role"));
    match (role.is_empty(), name.is_empty()) {
        (false, false) => format!("{role} ({name}, {})", from.ip()),
        (true, false) => format!("{name} ({})", from.ip()),
        _ => format!("A machine at {}", from.ip()),
    }
}

/// Interpret an `ipv4-change` request against this machine's current reading:
/// the adapter must exist with the same index and name and be eligible.
pub fn parse_ipv4_change(
    body: &Value,
    from: SocketAddr,
    now: Instant,
    local: Option<&crate::model::Snapshot>,
) -> Result<Incoming, String> {
    use crate::platform::net_change::{self, Ipv4Settings};
    let id = request_id(body).ok_or("invalid request id")?;
    let if_index = body
        .get("if_index")
        .and_then(Value::as_u64)
        .and_then(|i| u32::try_from(i).ok())
        .ok_or("missing adapter index")?;
    let adapter = text(body, "adapter");
    let network = local
        .into_iter()
        .flat_map(|s| s.networks())
        .find(|n| {
            n.if_index == Some(if_index) && n.name.chars().take(64).collect::<String>() == adapter
        })
        .ok_or("that adapter is not on this computer (any more)")?;
    if !net_change::eligible(network) {
        return Err("virtual, VPN and disconnected adapters cannot be changed".into());
    }
    let settings: Ipv4Settings = body
        .get("settings")
        .cloned()
        .ok_or("missing settings")
        .and_then(|v| serde_json::from_value(v).map_err(|_| "invalid settings"))?;
    net_change::validate(&settings)?;
    Ok(Incoming {
        id,
        action: Action::Ipv4Change {
            if_index,
            adapter,
            settings,
        },
        from: requester(body, from),
        received: now,
    })
}

/// The `ipv4-change` request line.
pub fn ipv4_change_line(
    id: &str,
    if_index: u32,
    adapter: &str,
    settings: &crate::platform::net_change::Ipv4Settings,
    local: &wire::Identity,
) -> Vec<u8> {
    let mut fields = Map::new();
    fields.insert("request_id".into(), id.into());
    fields.insert("if_index".into(), if_index.into());
    fields.insert(
        "adapter".into(),
        adapter.chars().take(64).collect::<String>().into(),
    );
    fields.insert(
        "settings".into(),
        serde_json::to_value(settings).expect("settings serialize"),
    );
    fields.insert("from_name".into(), local.name.clone().into());
    fields.insert("from_role".into(), local.role.clone().into());
    wire::request_line("ipv4-change", fields)
}

/// The `ipv4-confirm` line, sent to the target's new address.
pub fn ipv4_confirm_line(id: &str) -> Vec<u8> {
    let mut fields = Map::new();
    fields.insert("request_id".into(), id.into());
    wire::request_line("ipv4-confirm", fields)
}

/// Interpret an `app-launch` request against the applications this computer
/// lets others start (`allowed`, as it shares them); an error refuses it.
pub fn parse_app_launch(
    body: &Value,
    from: SocketAddr,
    now: Instant,
    allowed: &[crate::model::LaunchableApp],
) -> Result<Incoming, String> {
    let id = request_id(body).ok_or("invalid request id")?;
    let app = text(body, "application");
    let entry = allowed
        .iter()
        .find(|a| a.id == app)
        .ok_or("that application may not be started from another machine there")?;
    let relaunch = match text(body, "action").as_str() {
        "launch" => false,
        "relaunch" => true,
        _ => return Err("unknown action".into()),
    };
    let who = requester(body, from);
    Ok(Incoming {
        id,
        action: Action::AppLaunch {
            app: entry.id.clone(),
            name: entry.name.clone(),
            relaunch,
        },
        from: who,
        received: now,
    })
}

/// The `request-status` reply line for an outcome.
pub fn status_line(id: &str, outcome: &Outcome) -> Vec<u8> {
    let (state, detail) = outcome.wire();
    let mut fields = Map::new();
    fields.insert("request_id".into(), id.into());
    fields.insert("state".into(), state.into());
    fields.insert("detail".into(), detail.into());
    wire::reply_line("request-status", fields)
}

/// The `app-launch` request line.
pub fn app_launch_line(id: &str, app: &str, relaunch: bool, local: &wire::Identity) -> Vec<u8> {
    let mut fields = Map::new();
    fields.insert("request_id".into(), id.into());
    fields.insert("application".into(), app.into());
    fields.insert(
        "action".into(),
        if relaunch { "relaunch" } else { "launch" }.into(),
    );
    fields.insert("from_name".into(), local.name.clone().into());
    fields.insert("from_role".into(), local.role.clone().into());
    wire::request_line("app-launch", fields)
}

/// The `request-status` poll line.
pub fn status_query_line(id: &str) -> Vec<u8> {
    let mut fields = Map::new();
    fields.insert("request_id".into(), id.into());
    wire::request_line("request-status", fields)
}

/// A fresh, unguessable-enough request id (not a secret: consent protects).
pub fn new_request_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    format!("r{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn from() -> SocketAddr {
        "192.0.2.5:5000".parse().unwrap()
    }

    fn allowed() -> Vec<crate::model::LaunchableApp> {
        vec![
            crate::model::LaunchableApp {
                id: "powerpoint-video-monitor".into(),
                name: "PowerPoint Video Monitor".into(),
            },
            crate::model::LaunchableApp {
                id: "custom-millumin".into(),
                name: "Millumin".into(),
            },
        ]
    }

    fn request(id: &str, now: Instant) -> Incoming {
        parse_app_launch(
            &json!({"request_id": id, "application": "powerpoint-video-monitor", "action": "relaunch",
                    "from_name": "PC-1", "from_role": "Timer"}),
            from(),
            now,
            &allowed(),
        )
        .unwrap()
    }

    #[test]
    fn requests_are_validated() {
        let now = Instant::now();
        let incoming = request("r1", now);
        assert_eq!(incoming.from, "Timer (PC-1, 192.0.2.5)");
        assert!(
            incoming
                .question()
                .contains("close and restart PowerPoint Video Monitor")
        );
        for bad in [
            json!({"request_id": "r1", "application": "powerpoint", "action": "launch"}),
            json!({"request_id": "r1", "application": "powerpoint-video-monitor", "action": "kill"}),
            json!({"request_id": "BAD ID", "application": "powerpoint-video-monitor", "action": "launch"}),
            json!({"application": "powerpoint-video-monitor", "action": "launch"}),
        ] {
            assert!(
                parse_app_launch(&bad, from(), now, &allowed()).is_err(),
                "{bad}"
            );
        }
        // Applications the user added are accepted when this computer allows them.
        let custom = parse_app_launch(
            &json!({"request_id": "r3", "application": "custom-millumin", "action": "launch"}),
            from(),
            now,
            &allowed(),
        )
        .unwrap();
        assert!(custom.question().contains("start Millumin"));
        // Nothing is accepted when this computer shares no launchable list.
        assert!(
            parse_app_launch(
                &json!({"request_id": "r4", "application": "powerpoint-video-monitor", "action": "launch"}),
                from(),
                now,
                &[],
            )
            .is_err()
        );
        let anonymous = parse_app_launch(
            &json!({"request_id": "r2", "application": "powerpoint-video-monitor", "action": "launch"}),
            from(),
            now,
            &allowed(),
        )
        .unwrap();
        assert!(
            anonymous
                .question()
                .starts_with("A machine at 192.0.2.5 asks to start")
        );
    }

    #[test]
    fn one_request_waits_at_a_time_and_they_are_rate_limited() {
        let now = Instant::now();
        let mut inbox = Inbox::default();
        assert_eq!(
            inbox.receive(request("r1", now), now),
            Outcome::WaitingConsent
        );
        assert!(matches!(
            inbox.receive(request("r2", now), now),
            Outcome::Refused(_)
        ));
        let accepted = inbox.decide(true).unwrap();
        assert_eq!(accepted.id, "r1");
        assert_eq!(inbox.status("r1"), Outcome::Working("Accepted".into()));
        // Too soon after the last one.
        assert!(
            inbox
                .receive(request("r3", now + Duration::from_secs(1)), now)
                .label()
                .contains("too many")
        );
        let later = now + MIN_INTERVAL;
        assert_eq!(
            inbox.receive(request("r4", later), later),
            Outcome::WaitingConsent
        );
        assert!(inbox.decide(false).is_none());
        assert!(
            inbox
                .status("r4")
                .label()
                .contains("refused at that computer")
        );
        assert!(matches!(inbox.status("nope"), Outcome::Unknown(_)));
    }

    #[test]
    fn unanswered_requests_are_refused_on_timeout() {
        let now = Instant::now();
        let mut inbox = Inbox::default();
        inbox.receive(request("r1", now), now);
        assert_eq!(inbox.pending.as_ref().unwrap().seconds_left(now), 30);
        inbox.expire(now + CONSENT_TIMEOUT);
        assert!(inbox.pending.is_none());
        assert!(inbox.status("r1").label().contains("in time"));
        assert!(inbox.decide(true).is_none());
    }

    #[test]
    fn outcomes_are_bounded_and_round_trip_on_the_wire() {
        let mut inbox = Inbox::default();
        for i in 0..40 {
            inbox.set(&format!("r{i}"), Outcome::Done("ok".into()));
        }
        assert!(matches!(inbox.status("r0"), Outcome::Unknown(_)));
        for outcome in [
            Outcome::WaitingConsent,
            Outcome::Working("closing".into()),
            Outcome::Done("started".into()),
            Outcome::Refused("no".into()),
            Outcome::Failed("broken".into()),
            Outcome::Unknown("unknown request".into()),
        ] {
            let line = status_line("r1", &outcome);
            let reply = wire::parse_reply(line.trim_ascii_end()).unwrap();
            assert_eq!(Outcome::from_reply(&reply), outcome);
            assert!(!outcome.label().is_empty());
        }
        let future = json!({"type": "request-status", "state": "teleporting"});
        assert!(matches!(Outcome::from_reply(&future), Outcome::Unknown(_)));
        let unsupported =
            wire::parse_reply(wire::unsupported_line("app-launch").trim_ascii_end()).unwrap();
        assert!(
            Outcome::from_reply(&unsupported)
                .label()
                .contains("does not support")
        );
    }

    #[test]
    fn ipv4_change_requests_are_checked_against_this_machine() {
        use crate::platform::net_change::{Ipv4Settings, parse_form};
        let snapshot = crate::model::demo();
        let local = wire::Identity {
            name: "REQ".into(),
            ..wire::Identity::default()
        };
        let settings = parse_form(false, "10.0.0.12", "24", "", "").unwrap();
        let body = |index: u32, adapter: &str, settings: &Ipv4Settings| {
            let line = ipv4_change_line("r1", index, adapter, settings, &local);
            match wire::parse_request(line.trim_ascii_end()) {
                Ok(wire::Request::Other { body, .. }) => body,
                other => panic!("{other:?}"),
            }
        };
        let now = Instant::now();
        let adapter = &snapshot.networks()[0].name;
        let incoming =
            parse_ipv4_change(&body(12, adapter, &settings), from(), now, Some(&snapshot)).unwrap();
        assert!(incoming.question().contains("to 10.0.0.12/24"));
        assert_eq!(incoming.seconds_left(now), 60);
        let refuse = |b: Value, why: &str| {
            let error = parse_ipv4_change(&b, from(), now, Some(&snapshot)).unwrap_err();
            assert!(error.contains(why), "{error}");
        };
        refuse(body(99, adapter, &settings), "not on this computer");
        refuse(body(12, "Renamed", &settings), "not on this computer");
        let mut down = snapshot.clone();
        if let Ok(networks) = &mut down.networks {
            networks[0].state = crate::model::LinkState::Down;
        }
        assert!(
            parse_ipv4_change(&body(12, adapter, &settings), from(), now, Some(&down))
                .unwrap_err()
                .contains("disconnected")
        );
        let mut bad = body(12, adapter, &settings);
        bad["settings"]["addresses"][0][1] = 31.into();
        refuse(bad, "between 8");
        let mut garbage = body(12, adapter, &settings);
        garbage["settings"] = "x".into();
        refuse(garbage, "invalid settings");
        assert!(parse_ipv4_change(&body(12, adapter, &settings), from(), now, None).is_err());
        let confirm = ipv4_confirm_line("r1");
        assert!(wire::parse_request(confirm.trim_ascii_end()).is_ok());
    }

    #[test]
    fn request_lines_parse_back() {
        let local = wire::Identity {
            name: "PC-1".into(),
            role: "Timer".into(),
            ..wire::Identity::default()
        };
        let line = app_launch_line("r1", "powerpoint-video-monitor", true, &local);
        let Ok(wire::Request::Other { kind, body }) = wire::parse_request(line.trim_ascii_end())
        else {
            panic!("request line");
        };
        assert_eq!(kind, "app-launch");
        assert!(parse_app_launch(&body, from(), Instant::now(), &allowed()).is_ok());
        let poll = status_query_line("r1");
        assert!(wire::parse_request(poll.trim_ascii_end()).is_ok());
        let a = new_request_id();
        assert!(wire::is_capability(&a) && a != new_request_id());
    }
}
