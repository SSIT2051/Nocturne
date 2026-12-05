//! Block announcements and head selection.
//!
//! A node tells its peers "I am at height h with hash H". A peer that is
//! behind asks for the blocks; a peer that is ahead is ignored. When two
//! chains claim the same height the lower hash wins, which is arbitrary but
//! deterministic: every node makes the same choice from the same inputs.

use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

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

/// What the sync loop should do next, given our head and what peers claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Ask this peer for blocks from our height.
    Request { peer: std::net::SocketAddr, from: u64 },
    /// Tell this peer where we are.
    Announce { peer: std::net::SocketAddr },
    /// The peer holds a competing head at our height that wins the
    /// tie-break. Reorg is not implemented yet, so this is surfaced for the
    /// caller to log or refuse rather than silently ignored.
    Fork { peer: std::net::SocketAddr },
}

/// Plan one tick of the sync loop.
///
/// Peers ahead of us get a request; peers behind or level get an
/// announcement. The list is ordered so the caller's behaviour is
/// reproducible: requests first, then announcements, each by address.
pub fn plan(
    mine: Announcement,
    peers: &[(std::net::SocketAddr, Announcement)],
) -> Vec<Action> {
    let mut requests = Vec::new();
    let mut announces = Vec::new();
    let mut forks = Vec::new();
    for (addr, peer) in peers {
        if should_sync(peer, &mine) {
            requests.push(Action::Request {
                peer: *addr,
                from: mine.height + 1,
            });
        } else if preferred(&mine, peer) {
            announces.push(Action::Announce { peer: *addr });
        } else if preferred(peer, &mine) {
            forks.push(Action::Fork { peer: *addr });
        }
    }
    let key = |a: &Action| match a {
        Action::Request { peer, .. } | Action::Announce { peer } | Action::Fork { peer } => *peer,
    };
    requests.sort_by_key(key);
    announces.sort_by_key(key);
    forks.sort_by_key(key);
    requests.extend(announces);
    requests.extend(forks);
    requests
}

#[cfg(test)]
mod plan_tests {
    use super::*;
    use std::net::SocketAddr;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn head(height: u64, byte: u8) -> Announcement {
        Announcement {
            height,
            hash: [byte; 32],
        }
    }

    #[test]
    fn an_empty_table_produces_no_work() {
        assert!(plan(head(5, 1), &[]).is_empty());
    }

    #[test]
    fn a_peer_ahead_is_asked_for_the_next_block() {
        let actions = plan(head(5, 1), &[(addr(1), head(9, 2))]);
        assert_eq!(
            actions,
            vec![Action::Request {
                peer: addr(1),
                from: 6
            }]
        );
    }

    #[test]
    fn a_peer_behind_is_told_where_we_are() {
        let actions = plan(head(9, 1), &[(addr(1), head(5, 2))]);
        assert_eq!(actions, vec![Action::Announce { peer: addr(1) }]);
    }

    #[test]
    fn a_peer_at_our_height_is_left_alone() {
        let same = head(9, 5);
        assert!(plan(same, &[(addr(1), same)]).is_empty());
    }

    #[test]
    fn a_competing_head_is_surfaced_as_a_fork() {
        // Reorg is not implemented; the conflict must still be reported so it
        // is visible rather than silently dropped.
        assert_eq!(
            plan(head(9, 9), &[(addr(1), head(9, 1))]),
            vec![Action::Fork { peer: addr(1) }]
        );
        // We win the tie, so we tell the peer where we are instead.
        assert_eq!(
            plan(head(9, 1), &[(addr(1), head(9, 9))]),
            vec![Action::Announce { peer: addr(1) }]
        );
    }

    #[test]
    fn requests_come_before_announcements() {
        let actions = plan(
            head(5, 1),
            &[(addr(1), head(2, 1)), (addr(2), head(7, 1))],
        );
        assert_eq!(
            actions,
            vec![
                Action::Request {
                    peer: addr(2),
                    from: 6
                },
                Action::Announce { peer: addr(1) }
            ]
        );
    }
}

/// A request for blocks starting at a height.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockRequest {
    pub from: u64,
    pub count: u32,
}

impl BlockRequest {
    pub const MAX_COUNT: u32 = 128;

    /// Clamp a request so a peer cannot ask for the whole chain at once.
    pub fn clamped(self) -> Self {
        Self {
            from: self.from,
            count: self.count.min(Self::MAX_COUNT).max(1),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        bincode::serialize(self).expect("fixed-size request always encodes")
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        bincode::deserialize(bytes).ok()
    }
}

/// Serialise a run of blocks for the wire.
pub fn encode_blocks(blocks: &[nocturne_chain::Block]) -> Vec<u8> {
    bincode::serialize(blocks).expect("blocks always encode")
}

pub fn decode_blocks(bytes: &[u8]) -> Option<Vec<nocturne_chain::Block>> {
    bincode::deserialize(bytes).ok()
}

/// Heights to serve for `request`, given the heights we hold, in order.
pub fn next_range(available: &[u64], request: BlockRequest) -> Vec<u64> {
    let request = request.clamped();
    available
        .iter()
        .copied()
        .filter(|h| *h >= request.from)
        .take(request.count as usize)
        .collect()
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    #[test]
    fn a_request_round_trips() {
        let request = BlockRequest {
            from: 42,
            count: 8,
        };
        assert_eq!(BlockRequest::decode(&request.encode()), Some(request));
    }

    #[test]
    fn a_garbage_request_is_rejected() {
        assert_eq!(BlockRequest::decode(&[0xff; 3]), None);
    }

    #[test]
    fn a_request_is_clamped_to_the_maximum() {
        let clamped = BlockRequest {
            from: 1,
            count: 10_000,
        }
        .clamped();
        assert_eq!(clamped.count, BlockRequest::MAX_COUNT);
        assert_eq!(
            BlockRequest {
                from: 1,
                count: 0
            }
            .clamped()
            .count,
            1
        );
    }

    #[test]
    fn only_heights_at_or_after_the_request_are_served() {
        let available = [3, 4, 5, 6, 7];
        let range = next_range(
            &available,
            BlockRequest {
                from: 5,
                count: 2,
            },
        );
        assert_eq!(range, vec![5, 6]);
    }

    #[test]
    fn a_request_past_the_head_serves_nothing() {
        assert!(next_range(
            &[1, 2, 3],
            BlockRequest {
                from: 9,
                count: 4
            }
        )
        .is_empty());
    }

    #[test]
    fn an_empty_batch_round_trips() {
        let bytes = encode_blocks(&[]);
        assert_eq!(decode_blocks(&bytes), Some(Vec::new()));
    }

    #[test]
    fn a_truncated_batch_is_rejected() {
        assert_eq!(decode_blocks(&[1, 2, 3]), None);
    }
}
