//! Last-resort public proxies.
//!
//! Nocturne's own relays are the only ones that can carry multi-hop traffic.
//! When none are reachable a client may fall back to a public proxy, and that
//! is a strictly worse position: the operator can read, log or rewrite
//! everything, and many such endpoints are already blocked or malicious.
//!
//! So this module parses candidates and refuses them aggressively. It fetches
//! nothing; a caller supplies measurements and only endpoints that pass every
//! gate are ranked.

/// Shown to the user whenever a public proxy is in use.
pub const WARNING: &str = "Public proxy in use. Its operator can see and change \
everything you send. Do not sign in to anything, do not send money, and do not \
open work or private accounts while this is active.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Socks5,
    Http,
    Shadowsocks,
    Vless,
    Vmess,
    Trojan,
}

impl Protocol {
    /// Whether the tunnel can actually carry traffic over this kind of
    /// endpoint today. Parsing is not support.
    pub fn supported(&self) -> bool {
        matches!(self, Protocol::Socks5 | Protocol::Http)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
}

/// A measurement taken by the client, never by a list operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quality {
    pub latency_ms: u32,
    pub failures: u32,
    pub age_secs: u64,
    pub flagged: bool,
}

impl Quality {
    pub const MAX_LATENCY_MS: u32 = 400;
    pub const MAX_AGE_SECS: u64 = 1_800;

    /// Every gate must pass. One failure disqualifies: a proxy that dropped a
    /// connection once is not a proxy to put a session on.
    pub fn admissible(&self) -> bool {
        !self.flagged
            && self.failures == 0
            && self.latency_ms <= Self::MAX_LATENCY_MS
            && self.age_secs <= Self::MAX_AGE_SECS
    }
}

fn split_host_port(rest: &str) -> Option<(String, u16)> {
    let rest = rest.split(['/', '?', '#']).next()?;
    let (host, port) = rest.rsplit_once(':')?;
    if host.is_empty() {
        return None;
    }
    Some((host.to_string(), port.parse().ok()?))
}

/// Parse one line from a list or a subscription body.
pub fn parse_uri(line: &str) -> Option<Candidate> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (scheme, rest) = match line.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => {
            let (host, port) = split_host_port(line)?;
            return Some(Candidate {
                protocol: Protocol::Socks5,
                host,
                port,
            });
        }
    };
    let protocol = match scheme.as_str() {
        "socks5" | "socks" => Protocol::Socks5,
        "http" | "https" => Protocol::Http,
        "ss" => Protocol::Shadowsocks,
        "vless" => Protocol::Vless,
        "vmess" => Protocol::Vmess,
        "trojan" => Protocol::Trojan,
        _ => return None,
    };
    // Drop userinfo, which is where credentials live.
    let endpoint = match rest.rsplit_once('@') {
        Some((_, endpoint)) => endpoint,
        None => rest,
    };
    let (host, port) = split_host_port(endpoint)?;
    Some(Candidate {
        protocol,
        host,
        port,
    })
}

/// Keep only admissible, supported candidates, fastest first.
pub fn rank(measured: &[(Candidate, Quality)]) -> Vec<Candidate> {
    let mut usable: Vec<&(Candidate, Quality)> = measured
        .iter()
        .filter(|(c, q)| c.protocol.supported() && q.admissible())
        .collect();
    usable.sort_by_key(|(c, q)| (q.latency_ms, c.host.clone(), c.port));
    usable.into_iter().map(|(c, _)| c.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(latency_ms: u32, failures: u32, age_secs: u64, flagged: bool) -> Quality {
        Quality {
            latency_ms,
            failures,
            age_secs,
            flagged,
        }
    }

    fn cand(host: &str, port: u16) -> Candidate {
        Candidate {
            protocol: Protocol::Socks5,
            host: host.into(),
            port,
        }
    }

    #[test]
    fn the_common_list_formats_parse() {
        let ss = parse_uri("ss://YWVzLTI1Ni1nY206WlJwZ2FCZUd4dEVOSVhndmhwa1pCS3o5R25XUlMyZFljeDlPK2EyaXdOND0=@202.50.253.81:19999#x").expect("ss");
        assert_eq!((ss.protocol, ss.port), (Protocol::Shadowsocks, 19999));
        assert_eq!(ss.host, "202.50.253.81");

        let vless = parse_uri("vless://59b203b2-b1bc-4e9c-a9e5-ccb8f691bf72@134.185.81.5:47881?security=reality&type=tcp#x").expect("vless");
        assert_eq!(
            (vless.protocol, vless.host.as_str()),
            (Protocol::Vless, "134.185.81.5")
        );

        let trojan = parse_uri("trojan://pass@47.250.84.25:443?#x").expect("trojan");
        assert_eq!(trojan.protocol, Protocol::Trojan);

        let plain = parse_uri("127.0.0.1:1080").expect("plain");
        assert_eq!(plain.protocol, Protocol::Socks5);
        assert_eq!(plain.port, 1080);
    }

    #[test]
    fn credentials_are_not_kept() {
        let c = parse_uri("ss://user:secret@10.0.0.1:8388").expect("parse");
        assert_eq!(c.host, "10.0.0.1");
        assert!(!format!("{c:?}").contains("secret"));
    }

    #[test]
    fn malformed_lines_are_refused() {
        for line in ["", "#comment", "vless://no-port", "://x", "http://host:notaport"] {
            assert!(parse_uri(line).is_none(), "accepted {line:?}");
        }
    }

    #[test]
    fn only_supported_protocols_are_ranked() {
        let ranked = rank(&[
            (cand("fast.example", 1080), q(50, 0, 10, false)),
            (
                Candidate {
                    protocol: Protocol::Vless,
                    host: "x".into(),
                    port: 443,
                },
                q(20, 0, 10, false),
            ),
        ]);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].host, "fast.example");
    }

    #[test]
    fn a_single_failure_disqualifies() {
        assert!(!q(50, 1, 10, false).admissible());
    }

    #[test]
    fn slow_flagged_and_stale_are_disqualified() {
        assert!(!q(900, 0, 10, false).admissible(), "slow");
        assert!(!q(50, 0, 10, true).admissible(), "flagged");
        assert!(!q(50, 0, 7_200, false).admissible(), "stale");
        assert!(q(50, 0, 10, false).admissible());
    }

    #[test]
    fn ranking_orders_by_latency() {
        let ranked = rank(&[
            (cand("b", 1), q(200, 0, 5, false)),
            (cand("a", 2), q(20, 0, 5, false)),
        ]);
        assert_eq!(ranked[0].host, "a");
    }

    #[test]
    fn an_empty_pool_ranks_to_nothing() {
        assert!(rank(&[]).is_empty());
    }
}
