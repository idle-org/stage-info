//! Discovery wire format, protocol 1. Documented in `docs/interfaces/stage-info.md`.
//!
//! * UDP beacon datagrams carry a [`Message`] (`hello` or `bye`), at most
//!   [`MAX_DATAGRAM`] bytes.
//! * The TCP details server answers one [`Query`] line with one [`Info`] line,
//!   at most [`MAX_INFO`] bytes, then closes the connection.
//!
//! Every received value is validated and bounded; anything else is ignored.
use crate::{config::clean_role, model::Snapshot};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub const APP: &str = "stage-info";
pub const PROTOCOL: u32 = 1;
pub const MAX_DATAGRAM: usize = 1200;
pub const MAX_INFO: usize = 512 * 1024;
pub const MAX_ADDRESSES: usize = 32;
const MAX_TEXT: usize = 64;

/// Who a machine is and where to reach its details server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Identity {
    /// Stable per machine: derived from the computer name and hardware addresses.
    pub id: String,
    /// Computer name.
    pub name: String,
    /// User-entered machine role; empty when not set.
    #[serde(default)]
    pub role: String,
    /// Stage Info version.
    pub version: String,
    /// Operating system family, e.g. `windows`.
    pub os: String,
    /// TCP port of the details server; 0 while unavailable.
    pub port: u16,
    /// Addresses to reach the machine, most useful first.
    #[serde(default)]
    pub addresses: Vec<IpAddr>,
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
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Not a Stage Info message, malformed, or out of bounds: silently ignored.
    Invalid(String),
    /// A Stage Info message from a newer or older protocol: shown to the user.
    Incompatible { name: String, protocol: u32 },
}

#[derive(Deserialize)]
struct Envelope {
    app: String,
    protocol: u32,
    #[serde(default)]
    name: String,
}

fn check_envelope(bytes: &[u8]) -> Result<(), Rejected> {
    let envelope: Envelope =
        serde_json::from_slice(bytes).map_err(|e| Rejected::Invalid(e.to_string()))?;
    if envelope.app != APP {
        return Err(Rejected::Invalid("not a Stage Info message".into()));
    }
    if envelope.protocol != PROTOCOL {
        return Err(Rejected::Incompatible {
            name: envelope.name.chars().take(MAX_TEXT).collect(),
            protocol: envelope.protocol,
        });
    }
    Ok(())
}

pub fn hello(identity: &Identity) -> Message {
    Message::Hello {
        app: APP.into(),
        protocol: PROTOCOL,
        identity: identity.clone(),
    }
}

pub fn bye(id: &str) -> Message {
    Message::Bye {
        app: APP.into(),
        protocol: PROTOCOL,
        id: id.into(),
    }
}

/// Encode for UDP, dropping trailing addresses until the datagram fits.
pub fn encode_datagram(message: &Message) -> Vec<u8> {
    let mut message = message.clone();
    loop {
        let bytes = serde_json::to_vec(&message).expect("messages always serialize");
        match &mut message {
            Message::Hello { identity, .. }
                if bytes.len() > MAX_DATAGRAM && !identity.addresses.is_empty() =>
            {
                identity.addresses.pop();
            }
            _ => return bytes,
        }
    }
}

pub fn decode_datagram(bytes: &[u8]) -> Result<Message, Rejected> {
    if bytes.len() > MAX_DATAGRAM {
        return Err(Rejected::Invalid("datagram too large".into()));
    }
    check_envelope(bytes)?;
    let message: Message =
        serde_json::from_slice(bytes).map_err(|e| Rejected::Invalid(e.to_string()))?;
    match message {
        Message::Hello {
            app,
            protocol,
            identity,
        } => Ok(Message::Hello {
            app,
            protocol,
            identity: identity.validate().map_err(Rejected::Invalid)?,
        }),
        Message::Bye { app, protocol, id } => {
            let id = Identity {
                id,
                name: "x".into(),
                ..Identity::default()
            }
            .validate()
            .map_err(Rejected::Invalid)?
            .id;
            Ok(Message::Bye { app, protocol, id })
        }
    }
}

/// The one-line request sent to a details server.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub app: String,
    pub protocol: u32,
    #[serde(rename = "type")]
    pub kind: String,
}

pub fn query_line() -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&Query {
        app: APP.into(),
        protocol: PROTOCOL,
        kind: "query".into(),
    })
    .expect("queries always serialize");
    bytes.push(b'\n');
    bytes
}

pub fn is_query(line: &[u8]) -> bool {
    serde_json::from_slice::<Query>(line)
        .is_ok_and(|q| q.app == APP && q.protocol == PROTOCOL && q.kind == "query")
}

/// Everything a machine discloses: identity plus its latest live reading.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Info {
    pub app: String,
    pub protocol: u32,
    #[serde(flatten)]
    pub identity: Identity,
    /// `None` until the machine has finished its first live reading.
    pub snapshot: Option<Snapshot>,
}

pub fn encode_info(identity: &Identity, snapshot: Option<&Snapshot>) -> Vec<u8> {
    let info = Info {
        app: APP.into(),
        protocol: PROTOCOL,
        identity: identity.clone(),
        snapshot: snapshot.cloned(),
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
    if bytes.len() > MAX_INFO + 1 {
        return Err(Rejected::Invalid("details too large".into()));
    }
    check_envelope(bytes)?;
    let mut info: Info =
        serde_json::from_slice(bytes).map_err(|e| Rejected::Invalid(e.to_string()))?;
    info.identity = info.identity.validate().map_err(Rejected::Invalid)?;
    Ok(info)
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
    fn oversized_hello_drops_addresses_to_fit() {
        let mut big = identity();
        big.addresses = (0..200)
            .map(|i| IpAddr::V6(std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, i)))
            .collect();
        let bytes = encode_datagram(&super::hello(&big));
        assert!(bytes.len() <= MAX_DATAGRAM);
        let Ok(Message::Hello { identity, .. }) = decode_datagram(&bytes) else {
            panic!("still decodes");
        };
        assert!(!identity.addresses.is_empty() && identity.addresses.len() <= MAX_ADDRESSES);
    }

    #[test]
    fn foreign_invalid_and_incompatible_messages_are_rejected() {
        assert!(matches!(
            decode_datagram(b"garbage"),
            Err(Rejected::Invalid(_))
        ));
        assert!(matches!(
            decode_datagram(br#"{"app":"other","protocol":1,"type":"bye","id":"a"}"#),
            Err(Rejected::Invalid(_))
        ));
        assert_eq!(
            decode_datagram(br#"{"app":"stage-info","protocol":2,"type":"hello","name":"NEW-PC"}"#),
            Err(Rejected::Incompatible {
                name: "NEW-PC".into(),
                protocol: 2
            })
        );
        let mut bad_id = identity();
        bad_id.id = "../../etc".into();
        assert!(matches!(
            decode_datagram(&encode_datagram(&super::hello(&bad_id))),
            Err(Rejected::Invalid(_))
        ));
        assert!(matches!(
            decode_datagram(&vec![b' '; MAX_DATAGRAM + 1]),
            Err(Rejected::Invalid(_))
        ));
        assert!(matches!(
            decode_datagram(br#"{"app":"stage-info","protocol":1,"type":"bye","id":""}"#),
            Err(Rejected::Invalid(_))
        ));
    }

    #[test]
    fn received_text_is_cleaned_and_bounded() {
        let mut noisy = identity();
        noisy.name = format!("\u{7}{}", "N".repeat(500));
        noisy.role = "  Timer\n  ".into();
        noisy.addresses = vec![IpAddr::V4(Ipv4Addr::LOCALHOST); 100];
        let clean = noisy.validate().unwrap();
        assert_eq!(clean.name.chars().count(), MAX_TEXT);
        assert_eq!(clean.role, "Timer");
        assert_eq!(clean.addresses.len(), MAX_ADDRESSES);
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
        let snapshot = info.snapshot.unwrap();
        assert_eq!(snapshot.networks().len(), demo().networks().len());
        assert_eq!(
            snapshot.displays()[0].timing_label(),
            demo().displays()[0].timing_label()
        );
        let empty = decode_info(&encode_info(&identity(), None)).unwrap();
        assert!(empty.snapshot.is_none());
        assert!(decode_info(&vec![b' '; MAX_INFO + 2]).is_err());
    }

    #[test]
    fn invalid_snapshot_values_are_refused() {
        let text = String::from_utf8(encode_info(&identity(), Some(&demo()))).unwrap();
        let broken = text.replacen("\"prefix\":24", "\"prefix\":99", 1);
        assert!(decode_info(broken.as_bytes()).is_err());
    }

    #[test]
    fn queries_are_recognised() {
        let line = query_line();
        assert!(is_query(line.trim_ascii_end()));
        assert!(!is_query(b"GET / HTTP/1.1"));
        assert!(!is_query(
            br#"{"app":"stage-info","protocol":9,"type":"query"}"#
        ));
    }
}
