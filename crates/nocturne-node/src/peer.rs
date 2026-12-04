//! Peer health and backoff.
//!
//! A node should not hammer an unreachable peer every sync interval, and it
//! should prefer peers that recently answered. This manager keeps a small
//! per-peer state: consecutive failures, the next allowed attempt and the last
//! observed round-trip time.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::sync::RwLock;

const MAX_BACKOFF: Duration = Duration::from_secs(60);
const MAX_PEERS: usize = 64;

/// The mutable peer set plus the URL this node advertises to others.
///
/// Bootstrapping a node with one seed is enough: the discovery loop asks that
/// seed for `/v1/peers`, and every peer in the answer is merged into this book.
pub struct PeerBook {
    peers: RwLock<Vec<String>>,
    advertise: Option<String>,
}

impl PeerBook {
    pub fn new(peers: Vec<String>, advertise: Option<String>) -> Self {
        let advertise = advertise.as_deref().and_then(normalize_peer);
        let mut book = Vec::new();
        for peer in peers {
            if let Some(peer) = normalize_peer(&peer) {
                if Some(&peer) != advertise.as_ref() && !book.contains(&peer) {
                    book.push(peer);
                }
            }
        }
        book.truncate(MAX_PEERS);
        Self {
            peers: RwLock::new(book),
            advertise,
        }
    }

    /// Current peer set, excluding the advertised URL.
    pub async fn snapshot(&self) -> Vec<String> {
        self.peers.read().await.clone()
    }

    /// Merge newly learned peers. Returns the number added.
    pub async fn add(&self, candidates: impl IntoIterator<Item = String>) -> usize {
        let mut peers = self.peers.write().await;
        let mut added = 0;
        for candidate in candidates {
            if peers.len() >= MAX_PEERS {
                break;
            }
            let Some(peer) = normalize_peer(&candidate) else {
                continue;
            };
            if Some(&peer) == self.advertise.as_ref() || peers.contains(&peer) {
                continue;
            }
            peers.push(peer);
            added += 1;
        }
        added
    }

    /// The discovery response: known peers plus this node's advertised URL.
    pub async fn advertised(&self) -> Vec<String> {
        let mut peers = self.snapshot().await;
        if let Some(advertise) = &self.advertise {
            if !peers.contains(advertise) {
                peers.push(advertise.clone());
            }
        }
        peers
    }

    pub fn advertise(&self) -> Option<&str> {
        self.advertise.as_deref()
    }
}

fn normalize_peer(peer: &str) -> Option<String> {
    let peer = peer.trim().trim_end_matches('/');
    let rest = peer
        .strip_prefix("http://")
        .or_else(|| peer.strip_prefix("https://"))?;
    if rest.is_empty() {
        None
    } else {
        Some(peer.to_string())
    }
}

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

    #[tokio::test]
    async fn peer_book_deduplicates_and_normalizes_urls() {
        let book = PeerBook::new(
            vec!["http://a/".into(), "http://a".into(), "https://b".into()],
            None,
        );
        assert_eq!(book.snapshot().await, vec!["http://a", "https://b"]);
        assert_eq!(
            book.add(vec!["http://a".into(), "http://c/".into()]).await,
            1
        );
        assert_eq!(
            book.snapshot().await,
            vec!["http://a", "https://b", "http://c"]
        );
    }

    #[tokio::test]
    async fn peer_book_rejects_invalid_and_self_urls() {
        let book = PeerBook::new(vec!["not-a-url".into()], Some("http://self/".into()));
        assert!(book.snapshot().await.is_empty());
        assert_eq!(
            book.add(vec![
                "http://self".into(),
                "ftp://nope".into(),
                "http://ok".into()
            ])
            .await,
            1
        );
        assert_eq!(book.snapshot().await, vec!["http://ok"]);
        assert_eq!(book.advertised().await, vec!["http://ok", "http://self"]);
    }

    #[tokio::test]
    async fn peer_book_caps_the_set() {
        let book = PeerBook::new(Vec::new(), None);
        let candidates = (0..100).map(|i| format!("http://peer{i}"));
        assert_eq!(book.add(candidates).await, MAX_PEERS);
        assert_eq!(book.snapshot().await.len(), MAX_PEERS);
    }
}
