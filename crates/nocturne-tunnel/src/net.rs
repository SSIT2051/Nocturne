//! Destination policy for relays.
//!
//! A relay dials addresses on behalf of strangers. Without a policy it becomes
//! an SSRF pivot into its own operator's network. The default is therefore to
//! refuse loopback, private, link-local, multicast and documentation ranges,
//! and only reach public unicast addresses.

use std::net::IpAddr;

use tokio::net::lookup_host;

use crate::error::TunnelError;
use crate::socks5::Target;

/// Whether `ip` is a public unicast address a relay may dial.
pub fn is_public_ip(ip: IpAddr) -> bool {
    // IPv4-mapped IPv6 addresses (::ffff:a.b.c.d) must be judged by their
    // embedded IPv4 address, otherwise loopback and RFC1918 destinations slip
    // through the IPv6 branch.
    if let IpAddr::V6(v6) = ip {
        if let Some(v4) = v6.to_ipv4_mapped() {
            return is_public_ip(IpAddr::V4(v4));
        }
    }
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_documentation()
                || v4.octets()[0] == 0
                || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])))
        }
        IpAddr::V6(v6) => {
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local())
        }
    }
}

/// Resolve a target and return one address that passes the policy.
///
/// When `allow_private` is set the policy check is skipped, which is useful for
/// a self-hosted relay on a trusted LAN and for integration tests.
pub async fn resolve_target(
    target: &Target,
    allow_private: bool,
) -> Result<std::net::SocketAddr, TunnelError> {
    let mut last_error = None;
    let addrs = lookup_host(target.authority()).await.map_err(|e| {
        TunnelError::Forbidden(format!("cannot resolve {}: {e}", target.authority()))
    })?;

    for addr in addrs {
        if !allow_private && !is_public_ip(addr.ip()) {
            last_error = Some(TunnelError::Forbidden(format!(
                "{} resolves to a non-public address",
                target.authority()
            )));
            continue;
        }
        return Ok(addr);
    }
    Err(last_error.unwrap_or_else(|| {
        TunnelError::Forbidden(format!("{} has no usable address", target.authority()))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn private_ranges_are_refused() {
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1))));
        assert!(!is_public_ip(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
        assert!(!is_public_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!is_public_ip(IpAddr::V6(Ipv6Addr::new(
            0xfd00, 0, 0, 0, 0, 0, 0, 1
        ))));
    }

    #[test]
    fn ipv4_mapped_ipv6_is_judged_as_ipv4() {
        let mapped = |a: u8, b: u8, c: u8, d: u8| {
            IpAddr::V6(Ipv6Addr::new(
                0,
                0,
                0,
                0,
                0,
                0xffff,
                u16::from(a) << 8 | u16::from(b),
                u16::from(c) << 8 | u16::from(d),
            ))
        };
        assert!(!is_public_ip(mapped(127, 0, 0, 1)));
        assert!(!is_public_ip(mapped(10, 0, 0, 1)));
        assert!(!is_public_ip(mapped(192, 168, 1, 1)));
        assert!(!is_public_ip(mapped(169, 254, 1, 1)));
        assert!(is_public_ip(mapped(93, 184, 216, 34)));
    }

    #[test]
    fn public_addresses_are_allowed() {
        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
        assert!(is_public_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(is_public_ip(IpAddr::V6(Ipv6Addr::new(
            0x2606, 0x4700, 0, 0, 0, 0, 0, 1
        ))));
    }

    #[tokio::test]
    async fn loopback_target_is_refused_by_default() {
        let target = Target::new("127.0.0.1", 80);
        assert!(resolve_target(&target, false).await.is_err());
    }

    #[tokio::test]
    async fn loopback_target_is_allowed_when_configured() {
        let target = Target::new("127.0.0.1", 80);
        assert!(resolve_target(&target, true).await.is_ok());
    }
}
