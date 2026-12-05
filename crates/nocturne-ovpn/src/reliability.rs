//! The reliability window OpenVPN runs its TLS session over.
//!
//! Control packets carry a packet id. A peer must accept each id once, in
//! order, and acknowledge what it has seen. UDP gives none of that, so it is
//! built here rather than assumed.

/// How many received ids we are willing to remember for acknowledgement.
pub const ACK_WINDOW: usize = 4;

#[derive(Debug, Default)]
pub struct Reliability {
    next_outgoing: u32,
    /// Ids inside the window that we have accepted. Kept across ack clears so
    /// a replay is still recognised.
    seen: Vec<u32>,
    /// Ids waiting to be acknowledged.
    pending: Vec<u32>,
    highest_in_order: Option<u32>,
}

impl Reliability {
    pub fn new() -> Self {
        Self::default()
    }

    /// The id to stamp on the next control packet we send.
    pub fn next_packet_id(&mut self) -> u32 {
        let id = self.next_outgoing;
        self.next_outgoing = self.next_outgoing.wrapping_add(1);
        id
    }

    /// Accept an incoming id. Returns false for a replay, for an id far ahead
    /// of the window, or for one already seen.
    pub fn accept(&mut self, packet_id: u32) -> bool {
        if self.seen.contains(&packet_id) {
            return false;
        }
        if let Some(highest) = self.highest_in_order {
            // More than one gap ahead means the peer skipped; refuse rather
            // than buffer an unbounded reorder queue.
            if packet_id > highest.saturating_add(ACK_WINDOW as u32) {
                return false;
            }
        }
        self.seen.push(packet_id);
        if self.seen.len() > ACK_WINDOW {
            self.seen.remove(0);
        }
        self.pending.push(packet_id);
        if self.pending.len() > ACK_WINDOW {
            self.pending.remove(0);
        }
        self.highest_in_order = Some(match self.highest_in_order {
            Some(h) if h > packet_id => h,
            _ => packet_id,
        });
        true
    }

    /// Ids to acknowledge, oldest first.
    pub fn ack_ids(&self) -> &[u32] {
        &self.pending
    }

    /// Drop acknowledgements once they have been sent.
    pub fn clear_acks(&mut self) {
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outgoing_ids_are_sequential() {
        let mut r = Reliability::new();
        assert_eq!(
            [r.next_packet_id(), r.next_packet_id(), r.next_packet_id()],
            [0, 1, 2]
        );
    }

    #[test]
    fn an_in_order_stream_is_accepted() {
        let mut r = Reliability::new();
        assert!(r.accept(0));
        assert!(r.accept(1));
        assert!(r.accept(2));
        assert_eq!(r.ack_ids(), &[0, 1, 2]);
    }

    #[test]
    fn a_replay_is_refused() {
        let mut r = Reliability::new();
        assert!(r.accept(5));
        assert!(!r.accept(5));
        assert_eq!(r.ack_ids(), &[5]);
    }

    #[test]
    fn a_skip_beyond_the_window_is_refused() {
        let mut r = Reliability::new();
        assert!(r.accept(1));
        assert!(!r.accept(1 + ACK_WINDOW as u32 + 1));
    }

    #[test]
    fn the_ack_list_is_bounded() {
        let mut r = Reliability::new();
        for id in 0..10 {
            assert!(r.accept(id));
        }
        assert_eq!(r.ack_ids().len(), ACK_WINDOW);
        assert_eq!(r.ack_ids(), &[6, 7, 8, 9]);
    }

    #[test]
    fn clearing_acks_keeps_the_high_water_mark() {
        let mut r = Reliability::new();
        r.accept(4);
        r.clear_acks();
        assert!(r.ack_ids().is_empty());
        assert!(!r.accept(4), "a cleared ack must not forget the id");
        assert!(r.accept(5));
    }
}
