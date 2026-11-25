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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefreshRate {
    numerator: u32,
    denominator: u32,
}

impl RefreshRate {
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, String> {
        if numerator == 0 || denominator == 0 {
            return Err("Refresh rate numerator and denominator must be non-zero".into());
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    pub fn label(self) -> String {
        if self.numerator.is_multiple_of(self.denominator) {
            format!("{} Hz", self.numerator / self.denominator)
        } else {
            format!(
                "{:.2} Hz",
                f64::from(self.numerator) / f64::from(self.denominator)
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScanFormat {
    Progressive,
    InterlacedUpperFirst,
    InterlacedLowerFirst,
    Interlaced,
}

impl ScanFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Progressive => "Progressive",
            Self::InterlacedUpperFirst => "Interlaced · upper field first",
            Self::InterlacedLowerFirst => "Interlaced · lower field first",
            Self::Interlaced => "Interlaced",
        }
    }
}

#[derive(Debug)]
pub struct Display {
    pub name: String,
    pub desktop: Option<Pixels>,
    pub signal: Option<Pixels>,
    pub refresh_rate: Option<RefreshRate>,
    pub scan_format: Option<ScanFormat>,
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
    pub notes: Vec<String>,
}

pub fn demo() -> Snapshot {
    Snapshot {
        networks: vec![
            Network {
                name: "Ethernet — example show network".into(),
                addresses: vec![
                    Address {
                        ip: Ipv4Addr::new(192, 0, 2, 10),
                        prefix: 24,
                    },
                    Address {
                        ip: Ipv4Addr::new(198, 51, 100, 42),
                        prefix: 24,
                    },
                ],
            },
            Network {
                name: "Wi-Fi — example venue network".into(),
                addresses: vec![Address {
                    ip: Ipv4Addr::new(203, 0, 113, 27),
                    prefix: 24,
                }],
            },
            Network {
                name: "USB Ethernet — example disconnected adapter".into(),
                addresses: vec![],
            },
        ],
        displays: vec![
            Display {
                name: "Display 1 — example projector".into(),
                desktop: Some(Pixels(1920, 1080)),
                signal: Some(Pixels(3840, 2160)),
                refresh_rate: Some(RefreshRate::new(60_000, 1_001).unwrap()),
                scan_format: Some(ScanFormat::Progressive),
            },
            Display {
                name: "Display 2 — example confidence monitor".into(),
                desktop: Some(Pixels(1920, 1080)),
                signal: Some(Pixels(1920, 1080)),
                refresh_rate: Some(RefreshRate::new(50, 1).unwrap()),
                scan_format: Some(ScanFormat::Progressive),
            },
            Display {
                name: "Display 3 — example output with unknown signal".into(),
                desktop: Some(Pixels(1280, 720)),
                signal: None,
                refresh_rate: None,
                scan_format: None,
            },
        ],
        notes: vec![],
    }
}
