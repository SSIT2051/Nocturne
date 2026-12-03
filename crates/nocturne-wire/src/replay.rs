//! Bounded replay protection for handshake nonces.

use std::collections::HashMap;

/// Remembers recently seen handshake nonces for a fixed time window.
///
/// The cache is pruned lazily on insert, so its size is bounded by the number
/// of handshakes observed within `window` seconds rather than growing without
/// limit.
#[derive(Debug)]
pub struct ReplayCache {
    seen: HashMap<[u8; 16], u64>,
    window: u64,
}

impl ReplayCache {
    /// Create a cache that remembers nonces for `window` seconds.
    pub fn new(window: u64) -> Self {
        Self {
            seen: HashMap::new(),
            window,
        }
    }

    /// Record `nonce` at time `now`.
    ///
    /// Returns `false` if the nonce was already present, which means the
    /// handshake must be rejected.
    pub fn check_and_insert(&mut self, nonce: [u8; 16], now: u64) -> bool {
        self.seen
            .retain(|_, seen_at| now.saturating_sub(*seen_at) <= self.window);
        if self.seen.contains_key(&nonce) {
            return false;
        }
        self.seen.insert(nonce, now);
        true
    }

    /// Number of nonces currently remembered.
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_within_window() {
        let mut cache = ReplayCache::new(60);
        assert!(cache.check_and_insert([1u8; 16], 1000));
        assert!(!cache.check_and_insert([1u8; 16], 1001));
    }

    #[test]
    fn accepts_after_window_expires() {
        let mut cache = ReplayCache::new(60);
        assert!(cache.check_and_insert([1u8; 16], 1000));
        assert!(cache.check_and_insert([1u8; 16], 1100));
    }

    #[test]
    fn cache_is_pruned() {
        let mut cache = ReplayCache::new(10);
        for i in 0..100u8 {
            cache.check_and_insert([i; 16], 1000);
        }
        cache.check_and_insert([200u8; 16], 2000);
        assert_eq!(cache.len(), 1);
    }
}
