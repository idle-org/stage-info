//! Discovery wire format, protocol 2. Documented in `docs/interfaces/stage-info.md`.
//!
//! * UDP beacon datagrams carry a [`Message`] (`hello` or `bye`), at most
//!   [`MAX_DATAGRAM`] bytes.
//! * The TCP details server answers one request line with one reply line, at
//!   most [`MAX_INFO`] bytes, then closes the connection. A `query` is answered
//!   with [`Info`]; any request type it does not know with `unsupported`.
//!
//! Readers are tolerant ([`crate::tolerant`]): only `app`, `protocol` and the
//! machine `id` are required. Every other value may be missing, unknown or
//! invalid and then reads as unknown, item by item. Writers never change the
//! meaning of a field; they add new ones.
use crate::{config::clean_role, model::Snapshot, tolerant};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::IpAddr;

pub const APP: &str = "stage-info";
/// Major protocol: a different major is incompatible and only named in a notice.
pub const PROTOCOL: u32 = 2;
/// Minor protocol: additive changes only; a higher minor is always readable.
pub const MINOR: u32 = 1;
pub const MAX_DATAGRAM: usize = 1200;
pub const MAX_INFO: usize = 512 * 1024;
pub const MAX_ADDRESSES: usize = 32;
pub const MAX_CAPABILITIES: usize = 32;
const MAX_TEXT: usize = 64;
const MAX_REQUEST: usize = 4096;

/// Who a machine is and where to reach its details server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    /// Stable per machine: derived from the computer name and hardware addresses.
    pub id: String,
    /// Computer name.
    #[serde(default, deserialize_with = "tolerant::text")]
    pub name: String,
    /// User-entered machine role; empty when not set.
    #[serde(default, deserialize_with = "tolerant::text")]
    pub role: String,
    /// Stage Info version.
    #[serde(default, deserialize_with = "tolerant::text")]
    pub version: String,
    /// Operating system family, e.g. `windows`.
    #[serde(default, deserialize_with = "tolerant::text")]
    pub os: String,
    /// TCP port of the details server; 0 while unavailable or unknown.
    #[serde(default, deserialize_with = "tolerant::value")]
    pub port: u16,
    /// Addresses to reach the machine, most useful first.
    #[serde(default, deserialize_with = "tolerant::list")]
    pub addresses: Vec<IpAddr>,
    /// Minor protocol version of the sender; stamped by the encoders.
    #[serde(default, deserialize_with = "tolerant::value")]
    pub minor: u32,
    /// Optional features this machine offers now, e.g. `"app-launch"`.
    /// Requests are only sent to machines that list them; unknown ones are ignored.
    #[serde(default, deserialize_with = "tolerant::texts")]
    pub capabilities: Vec<String>,
}

impl Identity {
    /// Check and bound every field received from the network.
    pub fn validate(mut self) -> Result<Self, String> {
        if self.id.is_empty()
            || self.id.len() > 32
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("invalid machine id".into());
        }
        let bound = |text: &str| -> String {
            text.chars()
                .filter(|c| !c.is_control())
                .take(MAX_TEXT)
                .collect()
        };
        self.name = bound(&self.name);
        if self.name.trim().is_empty() {
            self.name = "Unnamed computer".into();
        }
        self.role = clean_role(&self.role);
        self.version = bound(&self.version);
        self.os = bound(&self.os);
        self.addresses.truncate(MAX_ADDRESSES);
        self.capabilities.retain(|c| is_capability(c));
        self.capabilities.truncate(MAX_CAPABILITIES);
        Ok(self)
    }

    /// The machine offers this capability (see [`Identity::capabilities`]).
    pub fn offers(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

/// Capability names: 1–32 lowercase ASCII letters, digits or `-`.
pub fn is_capability(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Periodic announcement, broadcast and sent to manually added machines.
    Hello {
        app: String,
        protocol: u32,
        #[serde(flatten)]
        identity: Identity,
    },
    /// Sent once when sharing stops or the application closes.
    Bye {
        app: String,
        protocol: u32,
        id: String,
    },
}

/// Why a message was not accepted.
#[derive(Debug, PartialEq)]
pub enum Rejected {
    /// Not a Stage Info message, malformed, out of bounds, or a message type this
    /// version does not know: silently ignored.
    Invalid(String),
    /// A Stage Info message from another major protocol: shown to the user.
    Incompatible { name: String, protocol: u32 },
}

/// Parse JSON and check `app` and the major `protocol`.
fn envelope(bytes: &[u8]) -> Result<Value, Rejected> {
    let value: Value =
        serde_json::from_slice(bytes).map_err(|e| Rejected::Invalid(e.to_string()))?;
    if value.get("app").and_then(Value::as_str) != Some(APP) {
        return Err(Rejected::Invalid("not a Stage Info message".into()));
    }
    let Some(protocol) = value.get("protocol").and_then(Value::as_u64) else {
        return Err(Rejected::Invalid("missing protocol".into()));
    };
    if protocol != u64::from(PROTOCOL) {
        let name = value.get("name").and_then(Value::as_str).unwrap_or("");
        return Err(Rejected::Incompatible {
            name: name
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_TEXT)
                .collect(),
            protocol: u32::try_from(protocol).unwrap_or(u32::MAX),
        });
    }
    Ok(value)
}

fn kind(value: &Value) -> &str {
    value.get("type").and_then(Value::as_str).unwrap_or("")
}

fn identity_from(value: Value) -> Result<Identity, Rejected> {
    Identity::deserialize(value)
        .map_err(|e| Rejected::Invalid(e.to_string()))?
        .validate()
        .map_err(Rejected::Invalid)
}

/// Our identity as sent: the current minor version stamped in.
fn stamped(identity: &Identity) -> Identity {
    Identity {
        minor: MINOR,
        ..identity.clone()
    }
}

pub fn hello(identity: &Identity) -> Message {
    Message::Hello {
        app: APP.into(),
        protocol: PROTOCOL,
        identity: stamped(identity),
    }
}

pub fn bye(id: &str) -> Message {
    Message::Bye {
        app: APP.into(),
        protocol: PROTOCOL,
        id: id.into(),
    }
}

/// Encode for UDP, dropping trailing addresses, then capabilities, until the
/// datagram fits.
pub fn encode_datagram(message: &Message) -> Vec<u8> {
    let mut message = message.clone();
    loop {
        let bytes = serde_json::to_vec(&message).expect("messages always serialize");
        match &mut message {
            Message::Hello { identity, .. } if bytes.len() > MAX_DATAGRAM => {
                if identity.addresses.pop().is_none() && identity.capabilities.pop().is_none() {
                    return bytes;
                }
            }
            _ => return bytes,
        }
    }
}

pub fn decode_datagram(bytes: &[u8]) -> Result<Message, Rejected> {
    if bytes.len() > MAX_DATAGRAM {
        return Err(Rejected::Invalid("datagram too large".into()));
    }
    let value = envelope(bytes)?;
    match kind(&value) {
        "hello" => Ok(Message::Hello {
            app: APP.into(),
            protocol: PROTOCOL,
            identity: identity_from(value)?,
        }),
        "bye" => {
            let id = value.get("id").cloned().unwrap_or(Value::Null);
            let id = identity_from(serde_json::json!({ "id": id }))?.id;
            Ok(bye(&id))
        }
        other => Err(Rejected::Invalid(format!(
            "unknown message type {:?}",
            tolerant::clean(other)
        ))),
    }
}

/// A request line received by the details server.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Ask for [`Info`].
    Query,
    /// A request type this version does not handle; answered with
    /// [`unsupported_line`]. Later request types arrive here until handled.
    Other { kind: String, body: Value },
}

/// The one-line `query` request.
pub fn query_line() -> Vec<u8> {
    request_line("query", serde_json::Map::new())
}

/// A request line: envelope, `type`, and the given extra fields.
pub fn request_line(kind: &str, mut fields: serde_json::Map<String, Value>) -> Vec<u8> {
    fields.insert("app".into(), APP.into());
    fields.insert("protocol".into(), PROTOCOL.into());
    fields.insert("type".into(), kind.into());
    let mut bytes = serde_json::to_vec(&fields).expect("requests always serialize");
    bytes.push(b'\n');
    bytes
}

pub fn parse_request(line: &[u8]) -> Result<Request, Rejected> {
    if line.len() > MAX_REQUEST {
        return Err(Rejected::Invalid("request too large".into()));
    }
    let value = envelope(line)?;
    Ok(match kind(&value) {
        "query" => Request::Query,
        other => Request::Other {
            kind: tolerant::clean(other).chars().take(MAX_TEXT).collect(),
            body: value,
        },
    })
}

/// Structured answer to a request type this machine does not handle.
pub fn unsupported_line(kind: &str) -> Vec<u8> {
    let mut fields = serde_json::Map::new();
    fields.insert("request".into(), kind.into());
    reply_line("unsupported", fields)
}

/// A reply line: envelope, `type`, and the given extra fields.
pub fn reply_line(kind: &str, fields: serde_json::Map<String, Value>) -> Vec<u8> {
    request_line(kind, fields)
}

/// Parse a reply line of any type; the caller interprets `type`.
pub fn parse_reply(line: &[u8]) -> Result<Value, Rejected> {
    if line.len() > MAX_INFO + 1 {
        return Err(Rejected::Invalid("reply too large".into()));
    }
    envelope(line)
}

/// mDNS TXT keys and values for an identity: the single definition shared with
/// [`identity_from_txt`]. Capabilities are comma-separated in `caps`.
pub fn txt_properties(identity: &Identity) -> Vec<(&'static str, String)> {
    let mut caps = String::new();
    for capability in &identity.capabilities {
        if caps.len() + capability.len() + 1 > 200 {
            break;
        }
        if !caps.is_empty() {
            caps.push(',');
        }
        caps.push_str(capability);
    }
    vec![
        ("app", APP.into()),
        ("protocol", PROTOCOL.to_string()),
        ("minor", MINOR.to_string()),
        ("id", identity.id.clone()),
        ("name", identity.name.clone()),
        ("role", identity.role.clone()),
        ("version", identity.version.clone()),
        ("os", identity.os.clone()),
        ("caps", caps),
    ]
}

/// Read an identity from mDNS TXT values (`get` returns "" when missing).
/// The port and addresses come from the SRV and address records instead.
pub fn identity_from_txt(get: impl Fn(&str) -> String) -> Result<Identity, Rejected> {
    if get("app") != APP {
        return Err(Rejected::Invalid("not Stage Info".into()));
    }
    let protocol = get("protocol").parse::<u32>().unwrap_or(0);
    if protocol != PROTOCOL {
        return Err(Rejected::Incompatible {
            name: get("name").chars().take(MAX_TEXT).collect(),
            protocol,
        });
    }
    Identity {
        id: get("id"),
        name: get("name"),
        role: get("role"),
        version: get("version"),
        os: get("os"),
        minor: get("minor").parse().unwrap_or(0),
        capabilities: get("caps").split(',').map(str::to_string).collect(),
        ..Identity::default()
    }
    .validate()
    .map_err(Rejected::Invalid)
}

/// Everything a machine discloses: identity plus its latest live reading.
#[derive(Clone, Debug, Serialize)]
pub struct Info {
    pub app: String,
    pub protocol: u32,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(flatten)]
    pub identity: Identity,
    /// `None` until the machine has finished its first live reading.
    pub snapshot: Option<Snapshot>,
    /// Received values that were present but not understood and were dropped.
    #[serde(skip)]
    pub dropped: usize,
}

pub fn encode_info(identity: &Identity, snapshot: Option<&Snapshot>) -> Vec<u8> {
    let info = Info {
        app: APP.into(),
        protocol: PROTOCOL,
        kind: "info".into(),
        identity: stamped(identity),
        snapshot: snapshot.cloned(),
        dropped: 0,
    };
    let mut bytes = serde_json::to_vec(&info).expect("info always serializes");
    if bytes.len() > MAX_INFO {
        // Pathological machines: keep the identity, drop the details.
        bytes = serde_json::to_vec(&Info {
            snapshot: None,
            ..info
        })
        .expect("info always serializes");
    }
    bytes.push(b'\n');
    bytes
}

pub fn decode_info(bytes: &[u8]) -> Result<Info, Rejected> {
    let mut value = parse_reply(bytes)?;
    match kind(&value) {
        "info" => {}
        "unsupported" => return Err(Rejected::Invalid("the machine refused the query".into())),
        other => {
            return Err(Rejected::Invalid(format!(
                "unexpected reply {:?}",
                tolerant::clean(other)
            )));
        }
    }
    let raw_snapshot = value
        .as_object_mut()
        .and_then(|fields| fields.remove("snapshot"))
        .unwrap_or(Value::Null);
    let identity = identity_from(value)?;
    let (snapshot, dropped) =
        tolerant::counting(|| tolerant::parse::<Option<Snapshot>>(raw_snapshot));
    Ok(Info {
        app: APP.into(),
        protocol: PROTOCOL,
        kind: "info".into(),
        identity,
        snapshot,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::demo;
    use std::net::Ipv4Addr;

    fn identity() -> Identity {
        Identity {
            id: "0123456789abcdef".into(),
            name: "PLAYBACK-1".into(),
            role: "PowerPoint Main".into(),
            version: "0.8.7".into(),
            os: "windows".into(),
            port: 47474,
            addresses: vec![IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10))],
            minor: MINOR,
            capabilities: vec!["example-feature".into()],
        }
    }

    #[test]
    fn hello_and_bye_round_trip() {
        let hello = hello(&identity());
        assert_eq!(decode_datagram(&encode_datagram(&hello)), Ok(hello));
        let bye = bye("0123456789abcdef");
        assert_eq!(decode_datagram(&encode_datagram(&bye)), Ok(bye));
    }

    #[test]
    fn oversized_hello_drops_addresses_then_capabilities_to_fit() {
        let mut big = identity();
        big.addresses = (0..200)
            .map(|i| IpAddr::V6(std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, i)))
            .collect();
        let bytes = encode_datagram(&super::hello(&big));
        assert!(bytes.len() <= MAX_DATAGRAM);
        let Ok(Message::Hello { identity: got, .. }) = decode_datagram(&bytes) else {
            panic!("still decodes");
        };
        assert!(!got.addresses.is_empty() && got.addresses.len() <= MAX_ADDRESSES);
        let mut caps = identity();
        caps.addresses.clear();
        caps.capabilities = (0..100).map(|i| format!("capability-{i:03}")).collect();
        let bytes = encode_datagram(&super::hello(&caps));
        assert!(bytes.len() <= MAX_DATAGRAM);
        assert!(decode_datagram(&bytes).is_ok());
    }

    #[test]
    fn foreign_invalid_unknown_and_incompatible_messages() {
        let invalid = |bytes: &[u8]| matches!(decode_datagram(bytes), Err(Rejected::Invalid(_)));
        assert!(invalid(b"garbage"));
        assert!(invalid(
            br#"{"app":"other","protocol":2,"type":"bye","id":"a"}"#
        ));
        assert!(invalid(br#"{"app":"stage-info","type":"bye","id":"a"}"#));
        assert!(invalid(
            br#"{"app":"stage-info","protocol":2,"type":"bye","id":""}"#
        ));
        // A future message type is ignored, never treated as incompatible.
        assert!(invalid(
            br#"{"app":"stage-info","protocol":2,"type":"status","id":"a"}"#
        ));
        assert!(invalid(&vec![b' '; MAX_DATAGRAM + 1]));
        assert_eq!(
            decode_datagram(br#"{"app":"stage-info","protocol":3,"type":"hello","name":"NEW-PC"}"#),
            Err(Rejected::Incompatible {
                name: "NEW-PC".into(),
                protocol: 3
            })
        );
        let mut bad_id = identity();
        bad_id.id = "../../etc".into();
        assert!(invalid(&encode_datagram(&super::hello(&bad_id))));
    }

    #[test]
    fn received_text_and_capabilities_are_cleaned_and_bounded() {
        let mut noisy = identity();
        noisy.name = format!("\u{7}{}", "N".repeat(500));
        noisy.role = "  Timer\n  ".into();
        noisy.addresses = vec![IpAddr::V4(Ipv4Addr::LOCALHOST); 100];
        noisy.capabilities = vec!["ok-1".into(), "Bad Cap".into(), String::new()];
        noisy.capabilities.extend((0..50).map(|i| format!("c{i}")));
        let clean = noisy.validate().unwrap();
        assert_eq!(clean.name.chars().count(), MAX_TEXT);
        assert_eq!(clean.role, "Timer");
        assert_eq!(clean.addresses.len(), MAX_ADDRESSES);
        assert_eq!(clean.capabilities.len(), MAX_CAPABILITIES);
        assert!(clean.offers("ok-1") && !clean.offers("Bad Cap"));
        let mut blank = identity();
        blank.name = "  ".into();
        assert_eq!(blank.validate().unwrap().name, "Unnamed computer");
    }

    #[test]
    fn info_carries_the_full_snapshot() {
        let bytes = encode_info(&identity(), Some(&demo()));
        assert!(bytes.ends_with(b"\n"));
        let info = decode_info(&bytes).unwrap();
        assert_eq!(info.identity, identity());
        assert_eq!(info.dropped, 0);
        let snapshot = info.snapshot.unwrap();
        assert_eq!(snapshot.networks().len(), demo().networks().len());
        assert_eq!(
            snapshot.displays()[0].timing_label(),
            demo().displays()[0].timing_label()
        );
        let empty = decode_info(&encode_info(&identity(), None)).unwrap();
        assert!(empty.snapshot.is_none());
        assert!(decode_info(&vec![b' '; MAX_INFO + 2]).is_err());
        assert!(decode_info(&unsupported_line("query")).is_err());
        assert!(decode_info(br#"{"app":"stage-info","protocol":2,"type":"x","id":"a"}"#).is_err());
    }

    #[test]
    fn one_invalid_value_drops_only_that_item() {
        let text = String::from_utf8(encode_info(&identity(), Some(&demo()))).unwrap();
        let broken = text.replacen("\"prefix\":24", "\"prefix\":99", 1);
        let info = decode_info(broken.as_bytes()).unwrap();
        assert_eq!(info.dropped, 1);
        let snapshot = info.snapshot.unwrap();
        assert_eq!(
            snapshot.networks()[0].addresses.len(),
            demo().networks()[0].addresses.len() - 1
        );
        assert_eq!(snapshot.displays().len(), demo().displays().len());
    }

    #[test]
    fn requests_are_recognised_and_unknown_ones_answered() {
        let line = query_line();
        assert_eq!(parse_request(line.trim_ascii_end()), Ok(Request::Query));
        assert!(matches!(
            parse_request(b"GET / HTTP/1.1"),
            Err(Rejected::Invalid(_))
        ));
        assert!(matches!(
            parse_request(br#"{"app":"stage-info","protocol":9,"type":"query"}"#),
            Err(Rejected::Incompatible { protocol: 9, .. })
        ));
        let future = request_line("teleport", serde_json::Map::new());
        let Ok(Request::Other { kind, .. }) = parse_request(future.trim_ascii_end()) else {
            panic!("future requests are recognised");
        };
        assert_eq!(kind, "teleport");
        let answer = parse_reply(unsupported_line(&kind).trim_ascii_end()).unwrap();
        assert_eq!(answer["type"], "unsupported");
        assert_eq!(answer["request"], "teleport");
        assert!(parse_request(&vec![b' '; MAX_REQUEST + 1]).is_err());
    }

    #[test]
    fn mdns_txt_round_trips_from_one_definition() {
        let mut local = identity();
        local.capabilities = (0..40).map(|i| format!("feature-{i:02}")).collect();
        let txt = txt_properties(&local);
        let get = |key: &str| {
            txt.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert!(get("caps").len() <= 200);
        let read = identity_from_txt(get).unwrap();
        assert_eq!((read.id.as_str(), read.minor), (local.id.as_str(), MINOR));
        assert!(read.offers("feature-00"));
        let old = |key: &str| match key {
            "app" => APP.to_string(),
            "protocol" => "1".into(),
            "name" => "OLD-PC".into(),
            _ => String::new(),
        };
        assert_eq!(
            identity_from_txt(old),
            Err(Rejected::Incompatible {
                name: "OLD-PC".into(),
                protocol: 1
            })
        );
        assert!(matches!(
            identity_from_txt(|_| String::new()),
            Err(Rejected::Invalid(_))
        ));
    }
}
