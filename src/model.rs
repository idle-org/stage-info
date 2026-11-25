//! Desktop pixels and active signal pixels must never be conflated.
use std::net::Ipv4Addr;

#[derive(Clone, Debug)]
pub struct Address {
    pub ip: Ipv4Addr,
    prefix: u8,
}

impl Address {
    pub fn new(ip: Ipv4Addr, prefix: u8) -> Result<Self, String> {
        if prefix > 32 {
            return Err("IPv4 prefix must be between 0 and 32".into());
        }
        Ok(Self { ip, prefix })
    }
    pub fn mask_label(&self) -> String {
        let mask = u32::MAX
            .checked_shl(32 - u32::from(self.prefix))
            .unwrap_or(0);
        format!("{} /{}", Ipv4Addr::from(mask), self.prefix)
    }
}

#[derive(Debug)]
pub struct Network {
    pub name: String,
    pub addresses: Vec<Address>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pixels(pub u32, pub u32);

impl std::fmt::Display for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} × {}", self.0, self.1)
    }
}

#[derive(Debug)]
pub struct Display {
    pub name: String,
    pub desktop: Option<Pixels>,
    pub signal: Option<Pixels>,
}

impl Display {
    pub fn differs(&self) -> bool {
        matches!((self.desktop, self.signal), (Some(a), Some(b)) if a != b)
    }
}

#[derive(Default, Debug)]
pub struct Snapshot {
    pub networks: Vec<Network>,
    pub displays: Vec<Display>,
}

pub fn demo() -> Snapshot {
    Snapshot {
        networks: vec![Network {
            name: "Ethernet — example show network".into(),
            addresses: vec![Address {
                ip: Ipv4Addr::new(192, 0, 2, 10),
                prefix: 24,
            }],
        }],
        displays: vec![Display {
            name: "Display 1 — example projector".into(),
            desktop: Some(Pixels(1920, 1080)),
            signal: Some(Pixels(3840, 2160)),
        }],
    }
}
