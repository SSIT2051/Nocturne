//! Peer table for gossip.
//!
//! The table is deliberately simple: a bounded map of reachable peers with
//! the height they last announced, a last-seen time and a failure count.
//! It decides nothing about consensus; it only answers "who should hear
//! about this block" and "who is worth dialling again".

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// Failures before a peer is dropped from the table.
pub const MAX_FAILURES: u32 = 3;

#[derive(Debug, Clone)]
pub struct Peer {
    pub identity: [u8; 32],
    pub height: u64,
    pub last_seen: Instant,
    pub failures: u32,
}

#[derive(Debug)]
pub struct PeerSet {
    peers: BTreeMap<SocketAddr, Peer>,
    capacity: usize,
}

impl PeerSet {
    pub fn new(capacity: usize) -> Self {
        Self {
            peers: BTreeMap::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn contains(&self, addr: &SocketAddr) -> bool {
        self.peers.contains_key(addr)
    }

    /// Add or refresh a peer. Returns false when the table is full and the
    /// peer did not displace anyone.
    pub fn add(&mut self, addr: SocketAddr, identity: [u8; 32], now: Instant) -> bool {
        if let Some(peer) = self.peers.get_mut(&addr) {
            peer.identity = identity;
            peer.last_seen = now;
            peer.failures = 0;
            return true;
        }
        if self.peers.len() >= self.capacity {
            return false;
        }
        self.peers.insert(
            addr,
            Peer {
                identity,
                height: 0,
                last_seen: now,
                failures: 0,
            },
        );
        true
    }

    pub fn remove(&mut self, addr: &SocketAddr) -> bool {
        self.peers.remove(addr).is_some()
    }

    /// Record that `addr` announced `height`. Unknown peers are ignored.
    pub fn mark_seen(&mut self, addr: &SocketAddr, height: u64, now: Instant) -> bool {
        match self.peers.get_mut(addr) {
            Some(peer) => {
                peer.height = height;
                peer.last_seen = now;
                peer.failures = 0;
                true
            }
            None => false,
        }
    }

    /// Record a failed dial. The peer is dropped after `MAX_FAILURES`.
    /// Returns true when it was evicted.
    pub fn record_failure(&mut self, addr: &SocketAddr) -> bool {
        let Some(peer) = self.peers.get_mut(addr) else {
            return false;
        };
        peer.failures += 1;
        if peer.failures >= MAX_FAILURES {
            self.peers.remove(addr);
            return true;
        }
        false
    }

    /// Highest height any peer has announced, or zero for an empty table.
    pub fn best_height(&self) -> u64 {
        self.peers.values().map(|p| p.height).max().unwrap_or(0)
    }

    /// Peers that claim a height above `mine`, lowest address first. These are
    /// the ones worth asking for blocks.
    pub fn ahead_of(&self, mine: u64) -> Vec<SocketAddr> {
        self.peers
            .iter()
            .filter(|(_, p)| p.height > mine)
            .map(|(addr, _)| *addr)
            .collect()
    }

    /// Up to `n` peers to announce a new block to, never including `except`.
    /// Selection is deterministic so tests do not depend on hash seeds.
    pub fn announce_targets(&self, n: usize, except: Option<SocketAddr>) -> Vec<SocketAddr> {
        self.peers
            .keys()
            .filter(|addr| Some(**addr) != except)
            .take(n)
            .copied()
            .collect()
    }

    /// Drop peers not heard from within `max_age`.
    pub fn prune_stale(&mut self, max_age: Duration, now: Instant) -> usize {
        let before = self.peers.len();
        self.peers
            .retain(|_, peer| now.saturating_duration_since(peer.last_seen) <= max_age);
        before - self.peers.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    #[test]
    fn adding_the_same_peer_twice_keeps_one_entry() {
        let mut set = PeerSet::new(8);
        let now = Instant::now();
        assert!(set.add(addr(1), [1; 32], now));
        assert!(set.add(addr(1), [2; 32], now));
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn a_full_table_refuses_new_peers() {
        let mut set = PeerSet::new(1);
        let now = Instant::now();
        assert!(set.add(addr(1), [1; 32], now));
        assert!(!set.add(addr(2), [2; 32], now));
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn three_failures_evict_a_peer() {
        let mut set = PeerSet::new(4);
        let now = Instant::now();
        set.add(addr(1), [1; 32], now);
        assert!(!set.record_failure(&addr(1)));
        assert!(!set.record_failure(&addr(1)));
        assert!(set.record_failure(&addr(1)));
        assert!(!set.contains(&addr(1)));
    }

    #[test]
    fn stale_peers_are_pruned() {
        let mut set = PeerSet::new(4);
        let now = Instant::now();
        set.add(addr(1), [1; 32], now);
        set.add(addr(2), [2; 32], now);
        set.mark_seen(&addr(2), 5, now);
        let later = now + Duration::from_secs(600);
        assert_eq!(set.prune_stale(Duration::from_secs(300), later), 2);
        assert!(set.is_empty());
    }

    #[test]
    fn only_peers_ahead_are_asked_for_blocks() {
        let mut set = PeerSet::new(4);
        let now = Instant::now();
        set.add(addr(1), [1; 32], now);
        set.add(addr(2), [2; 32], now);
        set.mark_seen(&addr(1), 10, now);
        set.mark_seen(&addr(2), 12, now);
        assert_eq!(set.best_height(), 12);
        assert_eq!(set.ahead_of(11), vec![addr(2)]);
        assert!(set.ahead_of(12).is_empty());
    }

    #[test]
    fn announcements_skip_the_sender() {
        let mut set = PeerSet::new(4);
        let now = Instant::now();
        for port in 1..=3 {
            set.add(addr(port), [port as u8; 32], now);
        }
        let targets = set.announce_targets(3, Some(addr(1)));
        assert_eq!(targets, vec![addr(2), addr(3)]);
    }
}
