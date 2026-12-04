//! Peer health and backoff.
//!
//! A node should not hammer an unreachable peer every sync interval, and it
//! should prefer peers that recently answered. This manager keeps a small
//! per-peer state: consecutive failures, the next allowed attempt and the last
//! observed round-trip time.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_BACKOFF: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy)]
struct PeerState {
    failures: u32,
    retry_at: Instant,
    latency: Option<Duration>,
}

/// Tracks peer health for sync, gossip and voting.
#[derive(Default)]
pub struct PeerManager {
    peers: Mutex<HashMap<String, PeerState>>,
}

impl PeerManager {
    /// Peers that are due for an attempt, in stable order.
    pub fn due(&self, peers: &[String]) -> Vec<String> {
        let now = Instant::now();
        let state = self.lock();
        peers
            .iter()
            .filter(|peer| {
                state
                    .get(*peer)
                    .map(|entry| entry.retry_at <= now)
                    .unwrap_or(true)
            })
            .cloned()
            .collect()
    }

    /// Record a successful request and its round-trip time.
    pub fn success(&self, peer: &str, latency: Duration) {
        let mut state = self.lock();
        let entry = state.entry(peer.to_string()).or_insert(PeerState {
            failures: 0,
            retry_at: Instant::now(),
            latency: None,
        });
        entry.failures = 0;
        entry.retry_at = Instant::now();
        entry.latency = Some(latency);
    }

    /// Record a failure and back off exponentially, capped at one minute.
    pub fn failure(&self, peer: &str) {
        let mut state = self.lock();
        let entry = state.entry(peer.to_string()).or_insert(PeerState {
            failures: 0,
            retry_at: Instant::now(),
            latency: None,
        });
        entry.failures = entry.failures.saturating_add(1);
        let delay = Duration::from_secs(1)
            .saturating_mul(1u32 << entry.failures.min(6))
            .min(MAX_BACKOFF);
        entry.retry_at = Instant::now() + delay;
    }

    /// Current consecutive failure count, for tests and diagnostics.
    #[cfg(test)]
    pub fn failures(&self, peer: &str) -> u32 {
        self.lock()
            .get(peer)
            .map(|entry| entry.failures)
            .unwrap_or(0)
    }

    /// Last observed latency, if the peer has answered.
    #[cfg(test)]
    pub fn latency(&self, peer: &str) -> Option<Duration> {
        self.lock().get(peer).and_then(|entry| entry.latency)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, PeerState>> {
        match self.peers.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_backs_the_peer_off() {
        let manager = PeerManager::default();
        let peers = vec!["http://a".to_string()];
        assert_eq!(manager.due(&peers), peers);
        manager.failure("http://a");
        assert!(manager.due(&peers).is_empty());
        assert_eq!(manager.failures("http://a"), 1);
    }

    #[test]
    fn success_clears_the_backoff_and_records_latency() {
        let manager = PeerManager::default();
        manager.failure("http://a");
        manager.success("http://a", Duration::from_millis(12));
        assert_eq!(manager.failures("http://a"), 0);
        assert_eq!(manager.latency("http://a"), Some(Duration::from_millis(12)));
        assert_eq!(manager.due(&["http://a".to_string()]).len(), 1);
    }

    #[test]
    fn independent_peers_keep_independent_state() {
        let manager = PeerManager::default();
        manager.failure("http://a");
        assert!(manager.due(&["http://a".to_string()]).is_empty());
        assert_eq!(manager.due(&["http://b".to_string()]).len(), 1);
    }
}
