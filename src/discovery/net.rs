//! Discovery threads. Every socket is non-blocking or has a timeout, every
//! thread checks the stop flag at least every 250 ms, and a failure or panic
//! is reported as that channel's [`Health`] instead of reaching the window.
use super::{Channel, Health, Identity, Shared, wire};
use mdns_sd::{RecvTimeoutError, ServiceDaemon, ServiceEvent, ServiceInfo};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub const SERVICE_TYPE: &str = "_stage-info._tcp.local.";
const BEACON_INTERVAL: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(1000);
const IO_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn spawn_all(shared: &Arc<Shared>) -> Vec<JoinHandle<()>> {
    let mut workers = Vec::new();
    workers.extend(spawn(shared, "beacon", Channel::Broadcast, beacon_loop));
    workers.extend(spawn(shared, "details", Channel::Direct, details_server));
    workers.extend(spawn(shared, "checker", Channel::Direct, checker_loop));
    for (index, port) in shared.ports.mdns.clone().into_iter().enumerate() {
        let channel = if index == 0 {
            Channel::Mdns
        } else {
            Channel::MdnsBackup
        };
        workers.extend(spawn(shared, "mdns", channel, move |s| {
            mdns_loop(s, port, channel)
        }));
    }
    workers
}

/// Run a channel on its own thread; errors and panics become its health.
fn spawn(
    shared: &Arc<Shared>,
    name: &str,
    channel: Channel,
    body: impl FnOnce(&Shared) -> Result<(), String> + Send + 'static,
) -> Option<JoinHandle<()>> {
    let thread_shared = Arc::clone(shared);
    let spawned = std::thread::Builder::new()
        .name(format!("stage-info-{name}"))
        .spawn(move || {
            let outcome = catch_unwind(AssertUnwindSafe(|| body(&thread_shared)));
            let failure = match outcome {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some("stopped unexpectedly; restart sharing to retry".into()),
            };
            if let Some(error) = failure
                && !thread_shared.stopping()
            {
                thread_shared
                    .lock()
                    .set_health(channel, Health::Failed(error));
            }
        });
    match spawned {
        Ok(handle) => Some(handle),
        Err(error) => {
            shared
                .lock()
                .set_health(channel, Health::Failed(format!("could not start: {error}")));
            None
        }
    }
}

// ------------------------------------------------------------- UDP broadcast

/// IPv4 UDP socket that shares its port with other programs and may broadcast.
fn udp_socket(port: u16) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.set_broadcast(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    let socket: UdpSocket = socket.into();
    socket.set_nonblocking(true)?;
    Ok(socket)
}

fn beacon_loop(shared: &Shared) -> Result<(), String> {
    let mut listening = Vec::new();
    let mut problems = Vec::new();
    for port in &shared.ports.beacon {
        match udp_socket(*port) {
            Ok(socket) => listening.push((*port, socket)),
            Err(error) => problems.push(format!("UDP {port}: {error}")),
        }
    }
    let sender = match listening.first() {
        Some((_, socket)) => socket.try_clone().map_err(|e| e.to_string())?,
        None => udp_socket(0).map_err(|e| format!("cannot open any UDP socket: {e}"))?,
    };
    let ports: Vec<String> = listening.iter().map(|(p, _)| format!("UDP {p}")).collect();
    let base = if listening.is_empty() {
        Health::Degraded(format!(
            "Announcing only; cannot listen ({})",
            problems.join("; ")
        ))
    } else if problems.is_empty() {
        Health::Working(format!("Listening on {}", ports.join(" and ")))
    } else {
        Health::Degraded(format!(
            "Listening on {} only ({})",
            ports.join(", "),
            problems.join("; ")
        ))
    };
    shared.lock().set_health(Channel::Broadcast, base.clone());

    let mut buffer = vec![0u8; wire::MAX_DATAGRAM + 1];
    let mut next_send = Instant::now();
    while !shared.stopping() {
        for (_, socket) in &listening {
            // Stops on WouldBlock (nothing left). Windows also reports an earlier
            // ICMP "port unreachable" as an error here; either way, retry next tick.
            while let Ok((length, from)) = socket.recv_from(&mut buffer) {
                receive_datagram(shared, &buffer[..length], from);
            }
        }
        let now = Instant::now();
        if now >= next_send {
            next_send = now + BEACON_INTERVAL;
            let (message, targets) = {
                let state = shared.lock();
                (wire::hello(&state.local), beacon_targets(shared, &state))
            };
            let failures = send_all(&sender, &wire::encode_datagram(&message), &targets);
            let health = match failures {
                Some(error) => Health::Degraded(format!("Cannot send beacons: {error}")),
                None => base.clone(),
            };
            shared.lock().set_health(Channel::Broadcast, health);
        }
        std::thread::sleep(TICK);
    }
    let (message, targets) = {
        let state = shared.lock();
        (wire::bye(&state.local.id), beacon_targets(shared, &state))
    };
    let _ = send_all(&sender, &wire::encode_datagram(&message), &targets);
    Ok(())
}

/// Limited and directed broadcasts on every beacon port, plus manual machines.
fn beacon_targets(shared: &Shared, state: &super::State) -> Vec<SocketAddr> {
    let mut ips: Vec<IpAddr> = vec![IpAddr::V4(Ipv4Addr::BROADCAST)];
    ips.extend(state.broadcast_targets.iter().copied().map(IpAddr::V4));
    let mut targets: Vec<SocketAddr> = ips
        .iter()
        .flat_map(|ip| shared.ports.beacon.iter().map(|p| SocketAddr::new(*ip, *p)))
        .collect();
    for manual in &state.manual {
        if let Some(first) = manual.addresses.first()
            && first.is_ipv4()
        {
            targets.extend(
                shared
                    .ports
                    .beacon
                    .iter()
                    .map(|p| SocketAddr::new(first.ip(), *p)),
            );
        }
    }
    targets
}

/// Send to every target; report an error only when every send failed.
fn send_all(socket: &UdpSocket, bytes: &[u8], targets: &[SocketAddr]) -> Option<String> {
    let mut last_error = None;
    let mut any = false;
    for target in targets {
        match socket.send_to(bytes, target) {
            Ok(_) => any = true,
            Err(error) => last_error = Some(error.to_string()),
        }
    }
    if any { None } else { last_error }
}

fn receive_datagram(shared: &Shared, bytes: &[u8], from: SocketAddr) {
    match wire::decode_datagram(bytes) {
        Ok(wire::Message::Hello { identity, .. }) => {
            shared.lock().heard(
                identity,
                Channel::Broadcast,
                Some(from.ip()),
                Instant::now(),
            );
        }
        Ok(wire::Message::Bye { id, .. }) => shared.lock().bye(&id),
        Err(wire::Rejected::Incompatible { name, protocol }) => {
            shared
                .lock()
                .incompatible
                .insert(from.ip(), (name, protocol));
        }
        Err(wire::Rejected::Invalid(_)) => {}
    }
}

// ------------------------------------------------------------- TCP details

fn details_server(shared: &Shared) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut bound = None;
    for port in &shared.ports.details {
        match TcpListener::bind((Ipv4Addr::UNSPECIFIED, *port)) {
            Ok(listener) => {
                bound = Some((*port, listener));
                break;
            }
            Err(error) => problems.push(format!("TCP {port}: {error}")),
        }
    }
    let (port, listener) = match bound {
        Some(found) => found,
        None => {
            let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
                .map_err(|e| format!("cannot answer detail requests: {e}"))?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            (port, listener)
        }
    };
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    {
        let mut state = shared.lock();
        state.local.port = port;
        state.local_generation += 1;
        let health = if problems.is_empty() {
            Health::Working(format!("Answering on TCP {port}"))
        } else {
            Health::Degraded(format!("Answering on TCP {port} ({})", problems.join("; ")))
        };
        state.set_health(Channel::Direct, health);
    }
    while !shared.stopping() {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = serve(shared, stream);
            }
            Err(_) => std::thread::sleep(TICK),
        }
    }
    Ok(())
}

/// Answer a request type other than `query`.
fn answer(
    shared: &Shared,
    kind: &str,
    body: &serde_json::Value,
    from: SocketAddr,
    reached: SocketAddr,
) -> Vec<u8> {
    use super::requests::{self, Outcome};
    let mut state = shared.lock();
    match kind {
        "app-launch" => {
            let id = body
                .get("request_id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| wire::is_capability(id))
                .unwrap_or("invalid")
                .to_string();
            if !state.local.offers(requests::APP_LAUNCH) {
                let refused = Outcome::Refused("remote launch is turned off there".into());
                return requests::status_line(&id, &refused);
            }
            let allowed = state
                .local_snapshot
                .as_ref()
                .map(|snapshot| snapshot.launchable.clone())
                .unwrap_or_default();
            let outcome = match requests::parse_app_launch(body, from, Instant::now(), &allowed) {
                Ok(incoming) => state.inbox.receive(incoming, Instant::now()),
                Err(reason) => Outcome::Refused(reason),
            };
            requests::status_line(&id, &outcome)
        }
        "ipv4-change" => {
            let id = body
                .get("request_id")
                .and_then(serde_json::Value::as_str)
                .filter(|id| wire::is_capability(id))
                .unwrap_or("invalid")
                .to_string();
            if !state.local.offers(crate::platform::net_change::CAPABILITY) {
                let refused = Outcome::Refused("network changes are not allowed there".into());
                return requests::status_line(&id, &refused);
            }
            let now = Instant::now();
            let outcome =
                match requests::parse_ipv4_change(body, from, now, state.local_snapshot.as_ref()) {
                    Ok(incoming) => state.inbox.receive(incoming, now),
                    Err(reason) => Outcome::Refused(reason),
                };
            requests::status_line(&id, &outcome)
        }
        "request-status" => {
            let id = body
                .get("request_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            state.inbox.expire(Instant::now());
            requests::status_line(id, &state.inbox.status(id))
        }
        "ipv4-confirm" => {
            let id = body
                .get("request_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            // Only a confirmation that reached us over the new address counts.
            if let Some((expected, address, flag)) = &state.ipv4_confirm
                && expected == id
                && reached.ip() == std::net::IpAddr::V4(*address)
            {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            requests::status_line(id, &state.inbox.status(id))
        }
        other => wire::unsupported_line(other),
    }
}

fn serve(shared: &Shared, mut stream: TcpStream) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut line = Vec::with_capacity(128);
    let mut byte = [0u8; 1];
    while line.len() < 1024 {
        if stream.read(&mut byte)? == 0 || byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    let reply = match wire::parse_request(&line) {
        Ok(wire::Request::Query) => {
            let state = shared.lock();
            wire::encode_info(&state.local, state.local_snapshot.as_ref())
        }
        Ok(wire::Request::Other { kind, body }) => answer(
            shared,
            &kind,
            &body,
            stream.peer_addr()?,
            stream.local_addr()?,
        ),
        // Another major protocol: answer with our identity only, so the other
        // side names this machine in its "different version" notice.
        Err(wire::Rejected::Incompatible { .. }) => wire::encode_info(&shared.lock().local, None),
        Err(wire::Rejected::Invalid(_)) => return Ok(()),
    };
    stream.write_all(&reply)?;
    stream.flush()
}

/// Ask one machine for everything it discloses.
pub fn fetch(addresses: &[SocketAddr]) -> Result<(wire::Info, SocketAddr), String> {
    let mut last_error = "no address to try".to_string();
    for address in addresses {
        match fetch_one(*address) {
            Ok(info) => return Ok((info, *address)),
            Err(error) => last_error = format!("{address}: {error}"),
        }
    }
    Err(last_error)
}

fn fetch_one(address: SocketAddr) -> Result<wire::Info, String> {
    let mut stream =
        TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|e| match e.kind() {
            io::ErrorKind::ConnectionRefused => {
                "refused (Stage Info not running there, or sharing is off)".to_string()
            }
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
                "no answer (offline, or blocked by a firewall)".to_string()
            }
            _ => e.to_string(),
        })?;
    stream
        .set_read_timeout(Some(IO_TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(IO_TIMEOUT)))
        .and_then(|()| stream.write_all(&wire::query_line()))
        .map_err(|e| e.to_string())?;
    let mut reply = Vec::new();
    stream
        .take((wire::MAX_INFO + 2) as u64)
        .read_to_end(&mut reply)
        .map_err(|e| e.to_string())?;
    wire::decode_info(reply.trim_ascii_end()).map_err(|rejected| match rejected {
        wire::Rejected::Incompatible { protocol, .. } => {
            format!("runs an incompatible Stage Info (protocol {protocol})")
        }
        wire::Rejected::Invalid(reason) => format!("unexpected answer: {reason}"),
    })
}

/// Send one request line and read one reply line, trying each address.
pub fn ask(addresses: &[SocketAddr], line: &[u8]) -> Result<serde_json::Value, String> {
    let mut last_error = "no address to try".to_string();
    for address in addresses {
        let attempt = (|| -> Result<serde_json::Value, String> {
            let mut stream =
                TcpStream::connect_timeout(address, CONNECT_TIMEOUT).map_err(|e| e.to_string())?;
            stream
                .set_read_timeout(Some(IO_TIMEOUT))
                .and_then(|()| stream.set_write_timeout(Some(IO_TIMEOUT)))
                .and_then(|()| stream.write_all(line))
                .map_err(|e| e.to_string())?;
            let mut reply = Vec::new();
            stream
                .take(64 * 1024)
                .read_to_end(&mut reply)
                .map_err(|e| e.to_string())?;
            wire::parse_reply(reply.trim_ascii_end()).map_err(|rejected| match rejected {
                wire::Rejected::Incompatible { protocol, .. } => {
                    format!("runs an incompatible Stage Info (protocol {protocol})")
                }
                wire::Rejected::Invalid(reason) => format!("unexpected answer: {reason}"),
            })
        })();
        match attempt {
            Ok(reply) => return Ok(reply),
            Err(error) => last_error = format!("{address}: {error}"),
        }
    }
    Err(last_error)
}

// ------------------------------------------------------------ direct checks

enum Job {
    Peer(String, Vec<SocketAddr>),
    Manual(String, Vec<SocketAddr>),
}

fn due_jobs(shared: &Shared, now: Instant) -> Vec<Job> {
    let mut state = shared.lock();
    let viewing = state.viewing.clone();
    let mut jobs = Vec::new();
    for manual in &mut state.manual {
        if manual
            .last_check
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(5))
        {
            manual.last_check = Some(now);
            jobs.push(Job::Manual(manual.text.clone(), manual.addresses.clone()));
        }
    }
    for (id, peer) in &mut state.peers {
        let broadcast_recent = peer
            .heard
            .get(&Channel::Broadcast)
            .is_some_and(|at| now.saturating_duration_since(*at) <= Duration::from_secs(5));
        let interval = if viewing.as_deref() == Some(id.as_str()) {
            Duration::from_secs(3)
        } else if peer.said_bye {
            Duration::from_secs(60)
        } else if broadcast_recent && peer.details.is_some() {
            Duration::from_secs(20)
        } else {
            Duration::from_secs(5)
        };
        if peer
            .last_check
            .is_none_or(|at| now.saturating_duration_since(at) >= interval)
        {
            let targets = peer.targets();
            if !targets.is_empty() {
                peer.last_check = Some(now);
                jobs.push(Job::Peer(id.clone(), targets));
            }
        }
    }
    jobs
}

fn checker_loop(shared: &Shared) -> Result<(), String> {
    while !shared.stopping() {
        for job in due_jobs(shared, Instant::now()) {
            if shared.stopping() {
                break;
            }
            match job {
                Job::Peer(id, targets) => {
                    let result = fetch(&targets);
                    let mut state = shared.lock();
                    match result {
                        Ok((info, from)) => {
                            let now = Instant::now();
                            if let Some(peer) =
                                state.heard(info.identity, Channel::Direct, Some(from.ip()), now)
                            {
                                if info.snapshot.is_some() {
                                    peer.details = info.snapshot;
                                    peer.details_at = Some(now);
                                    peer.details_dropped = info.dropped;
                                }
                                peer.details_error = None;
                            }
                        }
                        Err(error) => {
                            if let Some(peer) = state.peers.get_mut(&id) {
                                peer.details_error = Some(error);
                            }
                        }
                    }
                }
                Job::Manual(text, targets) => {
                    let result = fetch(&targets);
                    let mut state = shared.lock();
                    let now = Instant::now();
                    let outcome = match result {
                        Ok((info, from)) => {
                            let id = info.identity.id.clone();
                            if let Some(peer) =
                                state.heard(info.identity, Channel::Direct, Some(from.ip()), now)
                            {
                                if info.snapshot.is_some() {
                                    peer.details = info.snapshot;
                                    peer.details_at = Some(now);
                                    peer.details_dropped = info.dropped;
                                }
                                peer.details_error = None;
                            }
                            Ok(id)
                        }
                        Err(error) => Err(error),
                    };
                    if let Some(manual) = state.manual.iter_mut().find(|m| m.text == text) {
                        match outcome {
                            Ok(id) => {
                                manual.peer_id = Some(id);
                                manual.last_ok = Some(now);
                                manual.last_error = None;
                            }
                            Err(error) => manual.last_error = Some(error),
                        }
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

// --------------------------------------------------------------------- mDNS

fn dns_label(text: &str) -> String {
    let label: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(40)
        .collect();
    if label.is_empty() {
        "stage-info".into()
    } else {
        label
    }
}

fn service_info(local: &Identity) -> Result<ServiceInfo, String> {
    let short = &local.id[..local.id.len().min(6)];
    let name: String = local.name.chars().take(40).collect();
    let instance = format!("{name} [{short}]");
    let host = format!("{}-{short}.local.", dns_label(&local.name));
    let properties = wire::txt_properties(local);
    ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host,
        "",
        local.port,
        &properties[..],
    )
    .map(ServiceInfo::enable_addr_auto)
    .map_err(|e| e.to_string())
}

fn identity_from_service(service: &mdns_sd::ResolvedService) -> Result<Identity, wire::Rejected> {
    let get = |key: &str| {
        service
            .get_property_val_str(key)
            .unwrap_or_default()
            .to_string()
    };
    let mut addresses: Vec<IpAddr> = service
        .addresses
        .iter()
        .map(mdns_sd::ScopedIp::to_ip_addr)
        .collect();
    addresses.sort_by_key(|ip| (ip.is_ipv6(), *ip));
    let mut identity = wire::identity_from_txt(get)?;
    identity.port = service.port;
    addresses.truncate(wire::MAX_ADDRESSES);
    identity.addresses = addresses;
    Ok(identity)
}

fn mdns_loop(shared: &Shared, port: u16, channel: Channel) -> Result<(), String> {
    let daemon =
        ServiceDaemon::new_with_port(port).map_err(|e| format!("cannot use UDP {port}: {e}"))?;
    let receiver = daemon
        .browse(SERVICE_TYPE)
        .map_err(|e| format!("cannot browse on UDP {port}: {e}"))?;
    let working = Health::Working(format!("Announcing and browsing on UDP {port}"));
    shared.lock().set_health(channel, working.clone());
    let mut registered: Option<String> = None;
    let mut generation = u64::MAX;
    let mut names: HashMap<String, String> = HashMap::new();
    let result = loop {
        if shared.stopping() {
            break Ok(());
        }
        let (local, current) = {
            let state = shared.lock();
            (state.local.clone(), state.local_generation)
        };
        if current != generation && local.port != 0 {
            generation = current;
            if let Some(fullname) = registered.take() {
                let _ = daemon.unregister(&fullname);
            }
            let registration = service_info(&local).and_then(|info| {
                let fullname = info.get_fullname().to_string();
                daemon
                    .register(info)
                    .map(|()| fullname)
                    .map_err(|e| e.to_string())
            });
            let health = match registration {
                Ok(fullname) => {
                    registered = Some(fullname);
                    working.clone()
                }
                Err(error) => Health::Degraded(format!("Browsing only; cannot announce: {error}")),
            };
            shared.lock().set_health(channel, health);
        }
        match receiver.recv_timeout(Duration::from_millis(250)) {
            Ok(ServiceEvent::ServiceResolved(service)) => match identity_from_service(&service) {
                Ok(identity) => {
                    names.insert(service.fullname.clone(), identity.id.clone());
                    shared.lock().heard(identity, channel, None, Instant::now());
                }
                Err(wire::Rejected::Incompatible { name, protocol }) => {
                    if let Some(ip) = service.addresses.iter().next() {
                        shared
                            .lock()
                            .incompatible
                            .insert(ip.to_ip_addr(), (name, protocol));
                    }
                }
                Err(wire::Rejected::Invalid(_)) => {}
            },
            Ok(ServiceEvent::ServiceRemoved(_, fullname)) => {
                if let Some(id) = names.remove(&fullname) {
                    shared.lock().unlisted(&id, channel);
                }
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Err("the mDNS service stopped".into()),
        }
    };
    if let Some(fullname) = registered {
        let _ = daemon.unregister(&fullname);
        std::thread::sleep(TICK);
    }
    let _ = daemon.shutdown();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_labels_are_safe() {
        assert_eq!(dns_label("PLAYBACK 1 (Main)"), "playback-1--main");
        assert_eq!(dns_label("ÉÉ"), "stage-info");
        assert_eq!(dns_label(&"a".repeat(90)).len(), 40);
    }

    #[test]
    fn service_info_carries_identity_in_txt() {
        let local = Identity {
            id: "0123456789abcdef".into(),
            name: "PLAYBACK-1".into(),
            role: "Timer".into(),
            version: "0.8.7".into(),
            os: "linux".into(),
            port: 47474,
            addresses: vec![],
            ..Identity::default()
        };
        let info = service_info(&local).unwrap();
        assert!(info.get_fullname().starts_with("PLAYBACK-1 [012345]"));
        assert_eq!(info.get_property_val_str("role"), Some("Timer"));
        assert_eq!(info.get_property_val_str("protocol"), Some("2"));
        assert_eq!(info.get_port(), 47474);
    }

    #[test]
    fn beacon_datagrams_update_peers_and_flag_incompatible_versions() {
        use super::super::{Ports, State};
        let local = Identity {
            id: "self".into(),
            name: "SELF".into(),
            ..Identity::default()
        };
        let shared = Shared {
            stop: std::sync::atomic::AtomicBool::new(false),
            state: std::sync::Mutex::new(State::new(local, &Ports::default())),
            ports: Ports::default(),
        };
        let from: SocketAddr = "192.0.2.50:47474".parse().unwrap();
        let peer = Identity {
            id: "peer1".into(),
            name: "PEER".into(),
            role: "Timer".into(),
            version: "0.8.7".into(),
            os: "windows".into(),
            port: 47474,
            addresses: vec![],
            ..Identity::default()
        };
        // Sent through a real socket pair so encoding and the UDP path are exercised.
        let receiver = udp_socket(0).unwrap();
        let port = receiver.local_addr().unwrap().port();
        let sender = udp_socket(0).unwrap();
        let target = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        assert_eq!(
            send_all(
                &sender,
                &wire::encode_datagram(&wire::hello(&peer)),
                &[target]
            ),
            None
        );
        let mut buffer = [0u8; 2048];
        let deadline = Instant::now() + Duration::from_secs(5);
        let length = loop {
            if let Ok((length, _)) = receiver.recv_from(&mut buffer) {
                break length;
            }
            assert!(Instant::now() < deadline, "datagram never arrived");
            std::thread::sleep(Duration::from_millis(10));
        };
        receive_datagram(&shared, &buffer[..length], from);
        {
            let state = shared.lock();
            let known = &state.peers["peer1"];
            assert_eq!(known.identity.role, "Timer");
            assert_eq!(known.source, Some(from.ip()));
        }
        receive_datagram(&shared, &wire::encode_datagram(&wire::bye("peer1")), from);
        assert!(shared.lock().peers["peer1"].said_bye);
        receive_datagram(
            &shared,
            br#"{"app":"stage-info","protocol":7,"type":"hello","name":"FUTURE"}"#,
            from,
        );
        assert_eq!(
            shared.lock().incompatible.get(&from.ip()),
            Some(&("FUTURE".to_string(), 7))
        );
        receive_datagram(&shared, b"noise", from);
        // An IPv6 target on the IPv4 socket fails everywhere: reported once all fail.
        let impossible: SocketAddr = "[::1]:9".parse().unwrap();
        assert!(send_all(&sender, b"x", &[impossible]).is_some());
        assert_eq!(send_all(&sender, b"x", &[impossible, target]), None);
    }

    #[test]
    fn unreachable_fetch_reports_a_readable_reason() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = fetch(&[address]).unwrap_err();
        assert!(
            error.contains("refused") || error.contains("no answer"),
            "{error}"
        );
        assert_eq!(fetch(&[]).unwrap_err(), "no address to try");
    }
}
