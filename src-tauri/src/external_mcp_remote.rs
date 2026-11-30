//! Network admission for the opt-in external MCP direct transport.
//! This filter is not authentication: every admitted peer must still complete
//! the pinned encrypted handshake and present a valid scoped grant.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Accept only the address classes specified for direct MCP connections.
/// IPv4-mapped IPv6 is evaluated as IPv4 to prevent bypassing the filter.
pub(crate) fn allowed_direct_peer(ip: IpAddr) -> bool {
    fn v4(ip: Ipv4Addr) -> bool {
        let octets = ip.octets();
        ip.is_private() || ip.is_loopback()
            || (octets[0] == 100 && (64..=127).contains(&octets[1]))
    }
    match ip {
        IpAddr::V4(ip) => v4(ip),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => v4(ip),
            None => ip == Ipv6Addr::LOCALHOST || (ip.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admits_only_specified_network_classes() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "100.64.0.0", "100.127.255.255", "::1", "fc00::1", "fdff::1", "::ffff:10.1.2.3"] {
            assert!(allowed_direct_peer(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["0.0.0.0", "8.8.8.8", "172.15.255.255", "172.32.0.0", "100.63.255.255", "100.128.0.0", "169.254.1.1", "::", "fe80::1", "2001:4860::1", "::ffff:8.8.8.8"] {
            assert!(!allowed_direct_peer(ip.parse().unwrap()), "{ip}");
        }
    }
}
