//! `getifaddrs` network collection shared by Linux, macOS and the BSDs.
use super::classify::kind_from_name;
use crate::model::{AdapterKind, Address, AddressOrigin, LinkState, Network, mac_label};
use std::{
    collections::BTreeMap,
    ffi::CStr,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ptr,
};

pub fn network_interfaces() -> Result<Vec<Network>, String> {
    let mut head = ptr::null_mut();
    // SAFETY: `head` is a valid out-pointer and is freed exactly once by `IfAddrs`.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(format!(
            "Cannot read network interfaces: {}",
            std::io::Error::last_os_error()
        ));
    }
    struct IfAddrs(*mut libc::ifaddrs);
    impl Drop for IfAddrs {
        fn drop(&mut self) {
            // SAFETY: the pointer came from a successful `getifaddrs` call.
            unsafe { libc::freeifaddrs(self.0) };
        }
    }
    let guard = IfAddrs(head);
    let mut grouped: BTreeMap<String, Network> = BTreeMap::new();
    let mut item = guard.0;
    while !item.is_null() {
        // SAFETY: each node is owned by the live `IfAddrs` list.
        let current = unsafe { &*item };
        item = current.ifa_next;
        let flags = current.ifa_flags as libc::c_int;
        if current.ifa_name.is_null() || flags & libc::IFF_LOOPBACK != 0 {
            continue;
        }
        // SAFETY: `ifa_name` is a NUL-terminated string for the life of the list.
        let name = unsafe { CStr::from_ptr(current.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let network = grouped.entry(name.clone()).or_insert_with(|| {
            let kind = if flags & libc::IFF_POINTOPOINT != 0 {
                AdapterKind::Tunnel
            } else {
                kind_from_name(&name)
            };
            Network::new(name, kind, state_from_flags(flags))
        });
        if let Some(mac) = hardware_address(current.ifa_addr) {
            network.mac = Some(mac);
        }
        let (Some(ip), Some(mask)) = (
            ip_address(current.ifa_addr),
            ip_address(current.ifa_netmask),
        ) else {
            continue;
        };
        let Some(prefix) = prefix_from_mask(mask) else {
            continue;
        };
        if network.addresses.iter().any(|known| known.ip == ip) {
            continue;
        }
        let address = Address::new(ip, prefix)?;
        let origin = address.is_link_local().then_some(AddressOrigin::LinkLocal);
        network.addresses.push(address.with_origin(origin));
    }
    Ok(grouped
        .into_values()
        .map(|mut network| {
            network.addresses.sort_by_key(|address| address.ip);
            network
        })
        .collect())
}

fn state_from_flags(flags: libc::c_int) -> LinkState {
    if flags & libc::IFF_UP == 0 {
        LinkState::Down
    } else if flags & libc::IFF_RUNNING != 0 {
        LinkState::Up
    } else {
        LinkState::Down
    }
}

fn ip_address(address: *const libc::sockaddr) -> Option<IpAddr> {
    if address.is_null() {
        return None;
    }
    // SAFETY: the family is read from the common `sockaddr` prefix.
    match i32::from(unsafe { (*address).sa_family }) {
        libc::AF_INET => {
            // SAFETY: `getifaddrs` supplies a `sockaddr_in` for `AF_INET` entries.
            let raw = unsafe { (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr };
            Some(IpAddr::V4(Ipv4Addr::from(raw.to_ne_bytes())))
        }
        libc::AF_INET6 => {
            // SAFETY: `getifaddrs` supplies a `sockaddr_in6` for `AF_INET6` entries.
            let raw = unsafe { (*address.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr };
            Some(IpAddr::V6(Ipv6Addr::from(raw)))
        }
        _ => None,
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn hardware_address(address: *const libc::sockaddr) -> Option<String> {
    // SAFETY: the family is read from the common `sockaddr` prefix.
    if address.is_null() || i32::from(unsafe { (*address).sa_family }) != libc::AF_PACKET {
        return None;
    }
    // SAFETY: `getifaddrs` supplies a `sockaddr_ll` for `AF_PACKET` entries.
    let link = unsafe { &*address.cast::<libc::sockaddr_ll>() };
    let length = usize::from(link.sll_halen).min(link.sll_addr.len());
    mac_label(&link.sll_addr[..length])
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn hardware_address(address: *const libc::sockaddr) -> Option<String> {
    // SAFETY: the family is read from the common `sockaddr` prefix.
    if address.is_null() || i32::from(unsafe { (*address).sa_family }) != libc::AF_LINK {
        return None;
    }
    // SAFETY: `getifaddrs` supplies a `sockaddr_dl` for `AF_LINK` entries.
    let link = unsafe { &*address.cast::<libc::sockaddr_dl>() };
    let start = usize::from(link.sdl_nlen);
    let length = usize::from(link.sdl_alen);
    let data_offset = std::mem::offset_of!(libc::sockaddr_dl, sdl_data);
    if data_offset + start + length > usize::from(link.sdl_len).max(size_of::<libc::sockaddr_dl>())
    {
        return None;
    }
    // SAFETY: bounds were checked against the structure's own reported length.
    let bytes = unsafe {
        std::slice::from_raw_parts(link.sdl_data.as_ptr().cast::<u8>().add(start), length)
    };
    mac_label(bytes)
}

/// Prefix length for a contiguous IPv4 or IPv6 mask; `None` for non-contiguous masks.
pub fn prefix_from_mask(mask: IpAddr) -> Option<u8> {
    let bytes: Vec<u8> = match mask {
        IpAddr::V4(mask) => mask.octets().to_vec(),
        IpAddr::V6(mask) => mask.octets().to_vec(),
    };
    let mut prefix = 0u8;
    let mut ended = false;
    for byte in bytes {
        for bit in (0..8).rev() {
            let set = byte & (1 << bit) != 0;
            if set && ended {
                return None;
            }
            if set {
                prefix += 1;
            } else {
                ended = true;
            }
        }
    }
    Some(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_must_be_contiguous() {
        let v4 = |a, b, c, d| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
        assert_eq!(prefix_from_mask(v4(255, 255, 255, 0)), Some(24));
        assert_eq!(prefix_from_mask(v4(0, 0, 0, 0)), Some(0));
        assert_eq!(prefix_from_mask(v4(255, 255, 255, 255)), Some(32));
        assert_eq!(prefix_from_mask(v4(255, 0, 255, 0)), None);
        let v6: Ipv6Addr = "ffff:ffff:ffff:ffff::".parse().unwrap();
        assert_eq!(prefix_from_mask(IpAddr::V6(v6)), Some(64));
        let broken: Ipv6Addr = "ffff::ffff".parse().unwrap();
        assert_eq!(prefix_from_mask(IpAddr::V6(broken)), None);
    }

    #[test]
    fn interface_flags_map_to_link_state() {
        assert_eq!(
            state_from_flags(libc::IFF_UP | libc::IFF_RUNNING),
            LinkState::Up
        );
        assert_eq!(state_from_flags(libc::IFF_UP), LinkState::Down);
        assert_eq!(state_from_flags(0), LinkState::Down);
    }

    #[test]
    fn live_interfaces_exclude_loopback() {
        let networks = network_interfaces().expect("getifaddrs works on test hosts");
        for network in networks {
            assert!(network.addresses.iter().all(|a| !a.ip.is_loopback()));
        }
    }
}
