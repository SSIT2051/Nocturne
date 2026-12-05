//! Block announcements and head selection.
//!
//! A node tells its peers "I am at height h with hash H". A peer that is
//! behind asks for the blocks; a peer that is ahead is ignored. When two
//! chains claim the same height the lower hash wins, which is arbitrary but
//! deterministic: every node makes the same choice from the same inputs.

/// A head claim from a peer, or our own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Announcement {
    pub height: u64,
    pub hash: [u8; 32],
}

impl Announcement {
    /// Wire size: 8 bytes of height, 32 of hash.
    pub const LEN: usize = 40;

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut out = [0u8; Self::LEN];
        out[..8].copy_from_slice(&self.height.to_le_bytes());
        out[8..].copy_from_slice(&self.hash);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != Self::LEN {
            return None;
        }
        let mut height = [0u8; 8];
        height.copy_from_slice(&bytes[..8]);
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&bytes[8..]);
        Some(Self {
            height: u64::from_le_bytes(height),
            hash,
        })
    }
}

/// Whether `candidate` should replace `current` as our head.
///
/// Higher height wins. At equal height the lower hash wins so that two nodes
/// hearing the same pair in opposite orders still agree.
pub fn preferred(candidate: &Announcement, current: &Announcement) -> bool {
    candidate.height > current.height
        || (candidate.height == current.height && candidate.hash < current.hash)
}

/// Whether we should ask `peer` for blocks: it claims to be ahead of us.
pub fn should_sync(peer: &Announcement, mine: &Announcement) -> bool {
    peer.height > mine.height
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(height: u64, byte: u8) -> Announcement {
        Announcement {
            height,
            hash: [byte; 32],
        }
    }

    #[test]
    fn announcement_round_trips() {
        let a = head(42, 7);
        assert_eq!(Announcement::decode(&a.encode()), Some(a));
    }

    #[test]
    fn a_short_buffer_is_rejected() {
        assert_eq!(Announcement::decode(&[0u8; 39]), None);
        assert_eq!(Announcement::decode(&[0u8; 41]), None);
    }

    #[test]
    fn a_taller_chain_wins() {
        assert!(preferred(&head(11, 9), &head(10, 1)));
        assert!(!preferred(&head(10, 9), &head(11, 1)));
    }

    #[test]
    fn at_equal_height_the_lower_hash_wins() {
        assert!(preferred(&head(10, 1), &head(10, 2)));
        assert!(!preferred(&head(10, 2), &head(10, 1)));
        assert!(!preferred(&head(10, 3), &head(10, 3)));
    }

    #[test]
    fn selection_is_order_independent() {
        let a = head(10, 5);
        let b = head(10, 3);
        let c = head(9, 1);
        let mut forward = c;
        for candidate in [a, b] {
            if preferred(&candidate, &forward) {
                forward = candidate;
            }
        }
        let mut backward = c;
        for candidate in [b, a] {
            if preferred(&candidate, &backward) {
                backward = candidate;
            }
        }
        assert_eq!(forward, backward);
        assert_eq!(forward, b);
    }

    #[test]
    fn we_only_sync_from_peers_ahead() {
        assert!(should_sync(&head(12, 1), &head(11, 1)));
        assert!(!should_sync(&head(11, 1), &head(11, 2)));
    }
}
