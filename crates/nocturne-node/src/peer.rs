//! Peer health and backoff.
//!
//! A node should not hammer an unreachable peer every sync interval, and it
//! should prefer peers that recently answered. This manager keeps a small
//! per-peer state: consecutive failures, the next allowed attempt and the last
//! observed round-trip time.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nocturne_crypto::identity::verify;
use nocturne_crypto::{Address, Identity};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

const MAX_BACKOFF: Duration = Duration::from_secs(60);
const MAX_PEERS: usize = 64;
const PEER_RECORD_DOMAIN: &[u8] = b"nocturne/peer-record/v1";

/// The mutable peer set plus the URL this node advertises to others.
///
/// Bootstrapping a node with one seed is enough: the discovery loop asks that
/// seed for `/v1/peers`, and every peer in the answer is merged into this book.
pub struct PeerBook {
    peers: RwLock<Vec<String>>,
    records: RwLock<HashMap<String, PeerRecord>>,
    local: Option<PeerRecord>,
    advertise: Option<String>,
}

impl PeerBook {
    #[cfg(test)]
    pub fn new(peers: Vec<String>, advertise: Option<String>) -> Self {
        Self::with_identity(peers, advertise, None)
    }

    /// Build a book that signs its advertised URL with `identity`.
    pub fn with_identity(
        peers: Vec<String>,
        advertise: Option<String>,
        identity: Option<Identity>,
    ) -> Self {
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
        let local = match (advertise.as_ref(), identity) {
            (Some(url), Some(identity)) => Some(PeerRecord::sign(url, &identity)),
            _ => None,
        };
        Self {
            peers: RwLock::new(book),
            records: RwLock::new(HashMap::new()),
            local,
            advertise,
        }
    }

    /// Current peer set, excluding the advertised URL.
    pub async fn snapshot(&self) -> Vec<String> {
        self.peers.read().await.clone()
    }

    /// Merge newly learned peers. Returns the number added.
    #[cfg(test)]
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

    /// Merge authenticated records. Returns `(added, rejected)`.
    pub async fn add_records(
        &self,
        candidates: impl IntoIterator<Item = PeerRecord>,
    ) -> (usize, usize) {
        let mut peers = self.peers.write().await;
        let mut records = self.records.write().await;
        let mut added = 0;
        let mut rejected = 0;
        for candidate in candidates.into_iter().take(MAX_PEERS * 4) {
            let Some(record) = candidate.verified() else {
                rejected += 1;
                continue;
            };
            let is_self = Some(&record.url) == self.advertise.as_ref()
                || self
                    .local
                    .as_ref()
                    .is_some_and(|local| local.url == record.url);
            if is_self {
                continue;
            }
            if records
                .get(&record.url)
                .is_some_and(|known| known.sequence >= record.sequence)
            {
                continue;
            }
            if !peers.contains(&record.url) {
                if peers.len() >= MAX_PEERS {
                    rejected += 1;
                    continue;
                }
                peers.push(record.url.clone());
                added += 1;
            }
            records.insert(record.url.clone(), record);
        }
        (added, rejected)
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

    /// Signed records for every peer, including this node's own record.
    pub async fn records(&self) -> Vec<PeerRecord> {
        let mut records: Vec<PeerRecord> = self.records.read().await.values().cloned().collect();
        if let Some(local) = &self.local {
            records.retain(|record| record.url != local.url);
            records.push(local.clone());
        }
        records.sort_by(|a, b| a.url.cmp(&b.url));
        records
    }

    pub fn advertise(&self) -> Option<&str> {
        self.advertise.as_deref()
    }
}

/// A peer URL bound to the Ed25519 identity that controls it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerRecord {
    pub url: String,
    /// Hex-encoded Ed25519 public key.
    pub public_key: String,
    /// On-chain address derived from `public_key`.
    pub address: String,
    /// Monotonic version; a higher value replaces an older record for the URL.
    pub sequence: u64,
    /// Hex-encoded signature over the canonical record bytes.
    pub signature: String,
}

impl PeerRecord {
    pub fn sign(url: &str, identity: &Identity) -> Self {
        let sequence = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let public_key = identity.public_key();
        let signature = identity.sign_bytes(&Self::message(url, &public_key, sequence));
        Self {
            url: url.to_string(),
            public_key: hex::encode(public_key),
            address: identity.address().to_string(),
            sequence,
            signature: hex::encode(signature),
        }
    }

    /// Verify the signature, address binding and URL shape.
    pub fn verified(self) -> Option<Self> {
        let url = normalize_peer(&self.url)?;
        let public_key: [u8; 32] = hex::decode(&self.public_key).ok()?.try_into().ok()?;
        let expected = Address::from_public_key(&public_key);
        if self.address.parse::<Address>().ok()? != expected {
            return None;
        }
        let signature: [u8; 64] = hex::decode(&self.signature).ok()?.try_into().ok()?;
        verify(
            &public_key,
            &Self::message(&url, &public_key, self.sequence),
            &signature,
        )
        .ok()?;
        Some(Self { url, ..self })
    }

    fn message(url: &str, public_key: &[u8; 32], sequence: u64) -> Vec<u8> {
        let mut message = Vec::with_capacity(PEER_RECORD_DOMAIN.len() + 4 + url.len() + 32 + 8);
        message.extend_from_slice(PEER_RECORD_DOMAIN);
        message.extend_from_slice(&(url.len() as u32).to_be_bytes());
        message.extend_from_slice(url.as_bytes());
        message.extend_from_slice(public_key);
        message.extend_from_slice(&sequence.to_be_bytes());
        message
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
    async fn signed_records_are_verified_and_merged() {
        let identity = Identity::generate();
        let record = PeerRecord::sign("http://signed", &identity);
        assert!(record.clone().verified().is_some());
        let book = PeerBook::new(Vec::new(), None);
        assert_eq!(book.add_records(vec![record]).await, (1, 0));
        assert_eq!(book.snapshot().await, vec!["http://signed"]);
        assert_eq!(book.records().await.len(), 1);
    }

    #[tokio::test]
    async fn tampered_or_unsigned_records_are_rejected() {
        let identity = Identity::generate();
        let mut record = PeerRecord::sign("http://signed", &identity);
        record.url = "http://evil".into();
        let book = PeerBook::new(Vec::new(), None);
        assert_eq!(book.add_records(vec![record]).await, (0, 1));
        assert!(book.snapshot().await.is_empty());

        let mut record = PeerRecord::sign("http://signed", &identity);
        record.signature = "00".repeat(64);
        assert_eq!(book.add_records(vec![record]).await, (0, 1));
        assert!(book.snapshot().await.is_empty());
    }

    #[tokio::test]
    async fn older_records_do_not_replace_newer_ones() {
        let identity = Identity::generate();
        let mut older = PeerRecord::sign("http://signed", &identity);
        older.sequence = 10;
        older.signature = hex::encode(identity.sign_bytes(&PeerRecord::message(
            &older.url,
            &identity.public_key(),
            older.sequence,
        )));
        let mut newer = older.clone();
        newer.sequence = 11;
        newer.signature = hex::encode(identity.sign_bytes(&PeerRecord::message(
            &newer.url,
            &identity.public_key(),
            newer.sequence,
        )));
        let book = PeerBook::new(Vec::new(), None);
        assert_eq!(book.add_records(vec![newer]).await, (1, 0));
        assert_eq!(book.add_records(vec![older]).await, (0, 0));
        assert_eq!(book.records().await[0].sequence, 11);
    }

    #[tokio::test]
    async fn a_book_with_an_identity_advertises_its_own_record() {
        let identity = Identity::generate();
        let book = PeerBook::with_identity(
            Vec::new(),
            Some("http://self".into()),
            Some(identity.clone()),
        );
        let records = book.records().await;
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].url, "http://self");
        assert_eq!(records[0].address, identity.address().to_string());
        assert!(records[0].clone().verified().is_some());
    }

    #[tokio::test]
    async fn peer_book_caps_the_set() {
        let book = PeerBook::new(Vec::new(), None);
        let candidates = (0..100).map(|i| format!("http://peer{i}"));
        assert_eq!(book.add(candidates).await, MAX_PEERS);
        assert_eq!(book.snapshot().await.len(), MAX_PEERS);
    }
}
