//! Optional discovery of other Stage Info machines on the local network.
//!
//! Four independent channels find and check peers:
//!
//! | Channel | Transport |
//! | --- | --- |
//! | mDNS | DNS-SD `_stage-info._tcp` on the standard port 5353 |
//! | mDNS backup | the same service on [`Ports::mdns`]'s backup port, Stage Info only |
//! | UDP broadcast | `hello` beacons to the primary and backup beacon ports |
//! | Direct | TCP queries to known peers and manually added addresses |
//!
//! Each runs on its own thread, isolated from the others and from the window:
//! a failure or panic only marks that channel as failed. The window reads the
//! shared state under a short lock and never waits for the network.
mod net;
pub mod requests;
pub mod wire;

use crate::model::{AdapterKind, LinkState, Snapshot};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
pub use wire::Identity;

/// Heard directly within this time: online.
pub const ONLINE_WITHIN: Duration = Duration::from_secs(8);
/// Heard directly within this time: not responding; later: offline.
pub const OFFLINE_AFTER: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ports {
    /// mDNS ports: the standard 5353, then the Stage Info backup.
    pub mdns: Vec<u16>,
    /// UDP beacon ports: primary then backup. Beacons go to all of them.
    pub beacon: Vec<u16>,
    /// TCP details server ports, tried in order; the bound one is announced.
    pub details: Vec<u16>,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            mdns: vec![5353, 47353],
            beacon: vec![47474, 47475],
            details: vec![47474, 47475],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    Mdns,
    MdnsBackup,
    Broadcast,
    Direct,
}

impl Channel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mdns => "mDNS",
            Self::MdnsBackup => "mDNS backup port",
            Self::Broadcast => "UDP broadcast",
            Self::Direct => "Direct check",
        }
    }

    pub const ALL: [Self; 4] = [Self::Mdns, Self::MdnsBackup, Self::Broadcast, Self::Direct];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    Starting,
    Working(String),
    /// Running, with a problem worth showing (e.g. one of two ports failed).
    Degraded(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PeerStatus {
    Online,
    /// Listed by mDNS but never reachable directly (UDP/TCP probably blocked).
    ListedOnly,
    NotResponding,
    Offline,
}

impl PeerStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Online => "ONLINE",
            Self::ListedOnly => "LISTED ONLY",
            Self::NotResponding => "NOT RESPONDING",
            Self::Offline => "OFFLINE",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub identity: Identity,
    pub heard: BTreeMap<Channel, Instant>,
    /// mDNS channels currently listing this machine.
    pub listed: BTreeSet<Channel>,
    /// Source address of the last direct contact, the most reliable to reach.
    pub source: Option<IpAddr>,
    pub said_bye: bool,
    pub details: Option<Snapshot>,
    pub details_at: Option<Instant>,
    pub details_error: Option<String>,
    /// Values in the last details that were present but not understood
    /// (probably sent by a newer Stage Info) and were dropped.
    pub details_dropped: usize,
    pub last_check: Option<Instant>,
}

impl Peer {
    fn new(identity: Identity) -> Self {
        Self {
            identity,
            heard: BTreeMap::new(),
            listed: BTreeSet::new(),
            source: None,
            said_bye: false,
            details: None,
            details_at: None,
            details_error: None,
            details_dropped: 0,
            last_check: None,
        }
    }

    fn last_direct(&self) -> Option<Instant> {
        [Channel::Broadcast, Channel::Direct]
            .iter()
            .filter_map(|c| self.heard.get(c).copied())
            .max()
    }

    pub fn last_seen(&self) -> Option<Instant> {
        self.heard.values().copied().max()
    }

    pub fn status(&self, now: Instant) -> PeerStatus {
        if self.said_bye {
            return PeerStatus::Offline;
        }
        match self.last_direct() {
            Some(at) if now.saturating_duration_since(at) <= ONLINE_WITHIN => PeerStatus::Online,
            Some(at) if now.saturating_duration_since(at) <= OFFLINE_AFTER => {
                PeerStatus::NotResponding
            }
            Some(_) => PeerStatus::Offline,
            None if !self.listed.is_empty() => PeerStatus::ListedOnly,
            None => PeerStatus::Offline,
        }
    }

    /// Channels that heard this machine recently.
    pub fn recent_channels(&self, now: Instant) -> Vec<Channel> {
        Channel::ALL
            .into_iter()
            .filter(|c| {
                self.listed.contains(c)
                    || self
                        .heard
                        .get(c)
                        .is_some_and(|at| now.saturating_duration_since(*at) <= ONLINE_WITHIN)
            })
            .collect()
    }

    /// Where to try a direct check, most reliable first.
    pub fn targets(&self) -> Vec<SocketAddr> {
        if self.identity.port == 0 {
            return Vec::new();
        }
        let mut ips: Vec<IpAddr> = self.source.into_iter().collect();
        let mut listed = self.identity.addresses.clone();
        listed.sort_by_key(|ip| (ip.is_ipv6(), is_link_local(ip)));
        for ip in listed {
            if !ips.contains(&ip) && !ip.is_loopback() {
                ips.push(ip);
            }
        }
        ips.truncate(3);
        ips.into_iter()
            .map(|ip| SocketAddr::new(ip, self.identity.port))
            .collect()
    }
}

fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => v6.segments()[0] & 0xffc0 == 0xfe80,
    }
}

#[derive(Clone, Debug)]
pub struct ManualTarget {
    /// As the user typed it, normalised.
    pub text: String,
    pub addresses: Vec<SocketAddr>,
    pub peer_id: Option<String>,
    pub last_ok: Option<Instant>,
    pub last_error: Option<String>,
    pub last_check: Option<Instant>,
}

#[derive(Debug)]
pub struct State {
    pub local: Identity,
    pub local_snapshot: Option<Snapshot>,
    /// Bumped whenever the announced identity changes (mDNS re-registers).
    pub local_generation: u64,
    /// IPv4 directed-broadcast addresses of this machine's connected networks.
    pub broadcast_targets: Vec<Ipv4Addr>,
    pub peers: BTreeMap<String, Peer>,
    pub health: BTreeMap<Channel, Health>,
    pub manual: Vec<ManualTarget>,
    /// Stage Info machines speaking another protocol version, by address.
    pub incompatible: BTreeMap<IpAddr, (String, u32)>,
    /// Peer whose details are open: checked more often.
    pub viewing: Option<String>,
    /// Requests from other machines waiting for local consent, and outcomes.
    pub inbox: requests::Inbox,
    /// The IPv4 change waiting for confirmation: request id, the new address
    /// it must arrive on, and the flag the details server sets.
    pub ipv4_confirm: Option<(String, Ipv4Addr, Arc<AtomicBool>)>,
}

impl State {
    fn new(local: Identity, ports: &Ports) -> Self {
        let mut health = BTreeMap::new();
        if !ports.mdns.is_empty() {
            health.insert(Channel::Mdns, Health::Starting);
        }
        if ports.mdns.len() > 1 {
            health.insert(Channel::MdnsBackup, Health::Starting);
        }
        health.insert(Channel::Broadcast, Health::Starting);
        health.insert(Channel::Direct, Health::Starting);
        Self {
            local,
            local_snapshot: None,
            local_generation: 0,
            broadcast_targets: Vec::new(),
            peers: BTreeMap::new(),
            health,
            manual: Vec::new(),
            incompatible: BTreeMap::new(),
            viewing: None,
            inbox: requests::Inbox::default(),
            ipv4_confirm: None,
        }
    }

    /// Record contact with a machine. Our own announcements are ignored.
    pub fn heard(
        &mut self,
        identity: Identity,
        channel: Channel,
        source: Option<IpAddr>,
        now: Instant,
    ) -> Option<&mut Peer> {
        if identity.id == self.local.id {
            return None;
        }
        let peer = self
            .peers
            .entry(identity.id.clone())
            .or_insert_with(|| Peer::new(identity.clone()));
        // mDNS TXT records carry no addresses list of their own; keep what we know.
        let mut identity = identity;
        if identity.addresses.is_empty() {
            identity.addresses = peer.identity.addresses.clone();
        }
        if identity.port == 0 {
            identity.port = peer.identity.port;
        }
        peer.identity = identity;
        peer.heard.insert(channel, now);
        peer.said_bye = false;
        if matches!(channel, Channel::Mdns | Channel::MdnsBackup) {
            peer.listed.insert(channel);
        } else if let Some(source) = source {
            peer.source = Some(source);
        }
        Some(peer)
    }

    pub fn bye(&mut self, id: &str) {
        if let Some(peer) = self.peers.get_mut(id) {
            peer.said_bye = true;
        }
    }

    pub fn unlisted(&mut self, id: &str, channel: Channel) {
        if let Some(peer) = self.peers.get_mut(id) {
            peer.listed.remove(&channel);
        }
    }

    pub fn set_health(&mut self, channel: Channel, health: Health) {
        self.health.insert(channel, health);
    }

    /// Peers sorted for display: reachable first, then by role, then name.
    pub fn sorted_peers(&self, now: Instant) -> Vec<&Peer> {
        let mut peers: Vec<&Peer> = self.peers.values().collect();
        peers.sort_by_key(|p| {
            (
                p.status(now),
                p.identity.role.is_empty(),
                p.identity.role.to_lowercase(),
                p.identity.name.to_lowercase(),
            )
        });
        peers
    }
}

/// Parse `ip`, `ip:port` or `[ipv6]:port`. Without a port, every beacon port is tried.
pub fn parse_manual_address(text: &str) -> Result<(IpAddr, Option<u16>), String> {
    let text = text.trim();
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Ok((ip, None));
    }
    if let Ok(socket) = text.parse::<SocketAddr>() {
        if socket.port() == 0 {
            return Err("port must not be 0".into());
        }
        return Ok((socket.ip(), Some(socket.port())));
    }
    Err("expected an IP address such as 192.168.1.20 or 192.168.1.20:47474".into())
}

fn manual_target(text: &str, ports: &Ports) -> Result<ManualTarget, String> {
    let (ip, port) = parse_manual_address(text)?;
    let addresses = match port {
        Some(port) => vec![SocketAddr::new(ip, port)],
        None => ports
            .details
            .iter()
            .map(|port| SocketAddr::new(ip, *port))
            .collect(),
    };
    Ok(ManualTarget {
        text: port.map_or_else(|| ip.to_string(), |p| SocketAddr::new(ip, p).to_string()),
        addresses,
        peer_id: None,
        last_ok: None,
        last_error: None,
        last_check: None,
    })
}

/// Stable id: the same computer keeps it across restarts; cloned disk images
/// with the same computer name still differ by hardware address.
pub fn machine_id(computer: &str, snapshot: Option<&Snapshot>) -> String {
    let mut macs: Vec<&str> = snapshot
        .map(|s| {
            s.networks()
                .iter()
                .filter(|n| matches!(n.kind, AdapterKind::Ethernet | AdapterKind::WiFi))
                .filter_map(|n| n.mac.as_deref())
                .collect()
        })
        .unwrap_or_default();
    macs.sort_unstable();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in computer
        .to_lowercase()
        .bytes()
        .chain(macs.join(",").bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Addresses to announce: connected IPv4 first, then the rest.
pub fn announced_addresses(snapshot: &Snapshot) -> Vec<IpAddr> {
    let mut ranked: Vec<(u8, IpAddr)> = Vec::new();
    for network in snapshot.networks() {
        for address in &network.addresses {
            let rank = match (
                network.state == LinkState::Up,
                address.is_ipv4(),
                address.is_link_local(),
            ) {
                (true, true, false) => 0,
                (true, false, false) => 1,
                (true, _, true) => 2,
                _ => 3,
            };
            ranked.push((rank, address.ip));
        }
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    let mut out: Vec<IpAddr> = Vec::new();
    for (_, ip) in ranked {
        if !out.contains(&ip) && !ip.is_loopback() {
            out.push(ip);
        }
    }
    out.truncate(wire::MAX_ADDRESSES);
    out
}

/// Directed broadcast addresses of connected IPv4 networks, e.g. 192.168.1.255.
pub fn broadcast_targets(snapshot: &Snapshot) -> Vec<Ipv4Addr> {
    let mut targets = Vec::new();
    for network in snapshot.networks() {
        if network.state == LinkState::Down {
            continue;
        }
        for address in network.ipv4() {
            let IpAddr::V4(ip) = address.ip else { continue };
            let prefix = address.prefix();
            if prefix == 0 || prefix >= 31 {
                continue;
            }
            let host_bits = u32::MAX >> prefix;
            let target = Ipv4Addr::from(u32::from(ip) | host_bits);
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
    }
    targets
}

pub(crate) struct Shared {
    pub stop: AtomicBool,
    pub state: Mutex<State>,
    pub ports: Ports,
}

impl Shared {
    /// A panic elsewhere must never make the shared state unusable.
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Handle owned by the window. Dropping it stops every channel.
pub struct Discovery {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl Discovery {
    pub fn start(local: Identity, manual: &[String], ports: Ports) -> Self {
        let mut state = State::new(local, &ports);
        state.manual = manual
            .iter()
            .filter_map(|text| manual_target(text, &ports).ok())
            .collect();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            state: Mutex::new(state),
            ports,
        });
        let workers = net::spawn_all(&shared);
        Self { shared, workers }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.shared.lock()
    }

    /// Publish a new live reading: addresses and details follow it.
    pub fn set_snapshot(&self, snapshot: &Snapshot) {
        let mut state = self.state();
        let addresses = announced_addresses(snapshot);
        if addresses != state.local.addresses {
            state.local.addresses = addresses;
            state.local_generation += 1;
        }
        state.broadcast_targets = broadcast_targets(snapshot);
        state.local_snapshot = Some(snapshot.clone());
    }

    pub fn set_role(&self, role: &str) {
        let mut state = self.state();
        if state.local.role != role {
            state.local.role = role.to_string();
            state.local_generation += 1;
        }
    }

    /// Capabilities offered now (e.g. [`requests::APP_LAUNCH`] when enabled).
    pub fn set_capabilities(&self, capabilities: Vec<String>) {
        let mut state = self.state();
        if state.local.capabilities != capabilities {
            state.local.capabilities = capabilities;
            state.local_generation += 1;
        }
    }

    /// Expect an `ipv4-confirm` for `id` over `address`; returns the flag it sets.
    pub fn expect_ipv4_confirm(&self, id: &str, address: Ipv4Addr) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.state().ipv4_confirm = Some((id.to_string(), address, Arc::clone(&flag)));
        flag
    }

    /// Record a request's outcome for the requester (from any thread).
    pub fn reporter(&self) -> Reporter {
        Reporter(Arc::clone(&self.shared))
    }

    /// Our identity as other machines see it.
    pub fn local(&self) -> Identity {
        self.state().local.clone()
    }

    pub fn set_viewing(&self, id: Option<&str>) {
        self.state().viewing = id.map(str::to_string);
    }

    /// Add a machine to check directly. Returns the normalised text to save.
    pub fn add_manual(&self, text: &str) -> Result<String, String> {
        let target = manual_target(text, &self.shared.ports)?;
        let mut state = self.state();
        if state.manual.iter().any(|m| m.text == target.text) {
            return Err(format!("{} is already in the list", target.text));
        }
        if state.manual.len() >= crate::config::MANUAL_PEERS_MAX {
            return Err("too many manually added machines".into());
        }
        let normalised = target.text.clone();
        state.manual.push(target);
        Ok(normalised)
    }

    pub fn remove_manual(&self, text: &str) {
        self.state().manual.retain(|m| m.text != text);
    }

    /// Remove a machine from the list until it is heard again.
    pub fn forget(&self, id: &str) {
        self.state().peers.remove(id);
    }

    /// Signal every channel to stop, say goodbye, and wait briefly.
    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_millis(1500);
        for worker in self.workers.drain(..) {
            while !worker.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if worker.is_finished() {
                let _ = worker.join();
            }
        }
    }
}

/// Reports request outcomes into the shared state from worker threads.
#[derive(Clone)]
pub struct Reporter(Arc<Shared>);

impl Reporter {
    pub fn set(&self, id: &str, outcome: requests::Outcome) {
        self.0.lock().inbox.set(id, outcome);
    }

    /// Current addresses to reach a machine (they change after an IP change).
    pub fn peer_targets(&self, id: &str) -> Vec<SocketAddr> {
        self.0
            .lock()
            .peers
            .get(id)
            .map(Peer::targets)
            .unwrap_or_default()
    }
}

/// Send one request line to a machine and read its one-line reply. Blocking.
pub fn ask(addresses: &[SocketAddr], line: &[u8]) -> Result<serde_json::Value, String> {
    net::ask(addresses, line)
}

impl Drop for Discovery {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Address, Network, demo};

    fn identity(id: &str) -> Identity {
        Identity {
            id: id.into(),
            name: format!("PC-{id}"),
            role: String::new(),
            version: "0.8.7".into(),
            os: "windows".into(),
            port: 47474,
            addresses: vec!["192.0.2.10".parse().unwrap()],
            ..Identity::default()
        }
    }

    #[test]
    fn status_follows_direct_contact_mdns_listing_and_goodbye() {
        let start = Instant::now();
        let mut state = State::new(identity("self"), &Ports::default());
        assert!(
            state
                .heard(identity("self"), Channel::Broadcast, None, start)
                .is_none()
        );

        state.heard(identity("a"), Channel::Mdns, None, start);
        let peer = &state.peers["a"];
        assert_eq!(peer.status(start), PeerStatus::ListedOnly);
        assert_eq!(peer.recent_channels(start), [Channel::Mdns]);

        let source: IpAddr = "198.51.100.7".parse().unwrap();
        state.heard(identity("a"), Channel::Broadcast, Some(source), start);
        let peer = &state.peers["a"];
        assert_eq!(peer.status(start), PeerStatus::Online);
        assert_eq!(
            peer.status(start + Duration::from_secs(20)),
            PeerStatus::NotResponding
        );
        assert_eq!(
            peer.status(start + Duration::from_secs(60)),
            PeerStatus::Offline,
            "an mDNS listing does not keep a silent machine online"
        );
        assert_eq!(peer.targets()[0], SocketAddr::new(source, 47474));

        state.bye("a");
        assert_eq!(state.peers["a"].status(start), PeerStatus::Offline);
        state.heard(identity("a"), Channel::Direct, None, start);
        assert_eq!(state.peers["a"].status(start), PeerStatus::Online);

        state.unlisted("a", Channel::Mdns);
        assert!(state.peers["a"].listed.is_empty());
        let mut never = Peer::new(identity("b"));
        assert_eq!(never.status(start), PeerStatus::Offline);
        never.identity.port = 0;
        assert!(never.targets().is_empty());
    }

    #[test]
    fn mdns_updates_keep_known_addresses_and_port() {
        let now = Instant::now();
        let mut state = State::new(identity("self"), &Ports::default());
        state.heard(identity("a"), Channel::Broadcast, None, now);
        let mut sparse = identity("a");
        sparse.addresses.clear();
        sparse.port = 0;
        sparse.role = "Timer".into();
        state.heard(sparse, Channel::MdnsBackup, None, now);
        let peer = &state.peers["a"];
        assert_eq!(peer.identity.role, "Timer");
        assert_eq!(peer.identity.port, 47474);
        assert_eq!(peer.identity.addresses.len(), 1);
    }

    #[test]
    fn peers_sort_by_status_then_role_then_name() {
        let now = Instant::now();
        let mut state = State::new(identity("self"), &Ports::default());
        for (id, role) in [("a", ""), ("b", "Video"), ("c", "Audio")] {
            let mut ident = identity(id);
            ident.role = role.into();
            state.heard(ident, Channel::Broadcast, None, now);
        }
        state.heard(identity("d"), Channel::Mdns, None, now);
        state.bye("b");
        let order: Vec<_> = state
            .sorted_peers(now)
            .iter()
            .map(|p| p.identity.id.as_str())
            .collect();
        assert_eq!(order, ["c", "a", "d", "b"]);
    }

    #[test]
    fn manual_addresses_parse_with_and_without_port() {
        assert_eq!(
            parse_manual_address(" 10.0.0.5 "),
            Ok(("10.0.0.5".parse().unwrap(), None))
        );
        assert_eq!(
            parse_manual_address("10.0.0.5:5000"),
            Ok(("10.0.0.5".parse().unwrap(), Some(5000)))
        );
        assert_eq!(
            parse_manual_address("[2001:db8::1]:47475"),
            Ok(("2001:db8::1".parse().unwrap(), Some(47475)))
        );
        assert!(parse_manual_address("10.0.0.5:0").is_err());
        assert!(parse_manual_address("show-pc.local").is_err());
        let target = manual_target("10.0.0.5", &Ports::default()).unwrap();
        assert_eq!(target.addresses.len(), 2);
        assert_eq!(target.text, "10.0.0.5");
    }

    #[test]
    fn machine_id_is_stable_and_separates_cloned_names() {
        let snapshot = demo();
        let a = machine_id("PLAYBACK-1", Some(&snapshot));
        assert_eq!(a, machine_id("playback-1", Some(&snapshot)));
        assert_eq!(a.len(), 16);
        assert_ne!(a, machine_id("PLAYBACK-1", None));
        assert_ne!(machine_id("A", None), machine_id("B", None));
    }

    #[test]
    fn announced_addresses_and_broadcast_targets_follow_the_snapshot() {
        let snapshot = demo();
        let addresses = announced_addresses(&snapshot);
        assert_eq!(addresses[0], "192.0.2.10".parse::<IpAddr>().unwrap());
        assert!(
            addresses.iter().position(|ip| ip.is_ipv6())
                > addresses
                    .iter()
                    .position(|ip| *ip == "203.0.113.27".parse::<IpAddr>().unwrap())
        );
        let targets = broadcast_targets(&snapshot);
        assert!(targets.contains(&Ipv4Addr::new(192, 0, 2, 255)));
        assert!(targets.contains(&Ipv4Addr::new(169, 254, 255, 255)));

        let mut point = Network::new("ppp0", AdapterKind::Tunnel, LinkState::Up);
        point.addresses = vec![Address::new(Ipv4Addr::new(10, 1, 1, 1), 32).unwrap()];
        let mut down = Network::new("eth9", AdapterKind::Ethernet, LinkState::Down);
        down.addresses = vec![Address::new(Ipv4Addr::new(10, 2, 0, 1), 16).unwrap()];
        let snapshot = Snapshot {
            networks: Ok(vec![point, down]),
            ..Snapshot::default()
        };
        assert!(broadcast_targets(&snapshot).is_empty());
        assert_eq!(announced_addresses(&snapshot).len(), 2);
    }
}
