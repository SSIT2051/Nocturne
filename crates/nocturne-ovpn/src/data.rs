//! The encrypted data channel.
//!
//! Data packets carry a 64-bit packet id in the clear and are sealed with
//! ChaCha20-Poly1305, using that id as the nonce. A sliding window refuses
//! replays and anything too far behind, so a captured packet cannot be
//! replayed to produce a second delivery.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

/// How far behind the highest id we still accept packets.
pub const WINDOW: u64 = 64;

pub struct DataChannel {
    cipher: ChaCha20Poly1305,
    next_id: u64,
    highest: Option<u64>,
    seen: u64,
}

impl DataChannel {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(key.into()),
            next_id: 0,
            highest: None,
            seen: 0,
        }
    }

    fn nonce(packet_id: u64) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&packet_id.to_be_bytes());
        nonce
    }

    /// Encrypt a payload. Returns `packet id || ciphertext`.
    pub fn seal(&mut self, plaintext: &[u8]) -> Option<Vec<u8>> {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1)?;
        let sealed = self
            .cipher
            .encrypt(Nonce::from_slice(&Self::nonce(id)), plaintext)
            .ok()?;
        let mut out = Vec::with_capacity(8 + sealed.len());
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&sealed);
        Some(out)
    }

    /// Decrypt a received packet, refusing replays and stale ids.
    pub fn open(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        let (id_bytes, body) = packet.split_at_checked(8)?;
        let id = u64::from_be_bytes(id_bytes.try_into().ok()?);
        if !self.accept(id) {
            return None;
        }
        self.cipher
            .decrypt(Nonce::from_slice(&Self::nonce(id)), body)
            .ok()
    }

    fn accept(&mut self, id: u64) -> bool {
        match self.highest {
            None => {
                self.highest = Some(id);
                self.seen = 1;
                true
            }
            Some(highest) if id > highest => {
                let shift = id - highest;
                self.seen = if shift >= 64 { 1 } else { (self.seen << shift) | 1 };
                self.highest = Some(id);
                true
            }
            Some(highest) => {
                let back = highest - id;
                if back >= WINDOW {
                    return false;
                }
                let bit = 1u64 << back;
                if self.seen & bit != 0 {
                    return false;
                }
                self.seen |= bit;
                true
            }
        }
    }
}

impl std::fmt::Debug for DataChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataChannel")
            .field("next_id", &self.next_id)
            .field("highest", &self.highest)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (DataChannel, DataChannel) {
        let key = [4u8; 32];
        (DataChannel::new(&key), DataChannel::new(&key))
    }

    #[test]
    fn a_payload_round_trips() {
        let (mut a, mut b) = pair();
        let packet = a.seal(b"hello").expect("seal");
        assert_eq!(b.open(&packet).as_deref(), Some(&b"hello"[..]));
    }

    #[test]
    fn ids_are_sequential_and_in_the_clear() {
        let (mut a, _) = pair();
        let first = a.seal(b"x").expect("seal");
        let second = a.seal(b"y").expect("seal");
        assert_eq!(u64::from_be_bytes(first[..8].try_into().unwrap()), 0);
        assert_eq!(u64::from_be_bytes(second[..8].try_into().unwrap()), 1);
    }

    #[test]
    fn the_payload_is_not_visible() {
        let (mut a, _) = pair();
        let packet = a.seal(b"secret-token").expect("seal");
        assert!(!packet.windows(6).any(|w| w == b"secret"));
    }

    #[test]
    fn a_replay_is_refused() {
        let (mut a, mut b) = pair();
        let packet = a.seal(b"hello").expect("seal");
        assert!(b.open(&packet).is_some());
        assert!(b.open(&packet).is_none(), "second delivery must be refused");
    }

    #[test]
    fn an_old_packet_beyond_the_window_is_refused() {
        let (mut a, mut b) = pair();
        let stale = a.seal(b"old").expect("seal");
        for _ in 0..(WINDOW + 2) {
            let fresh = a.seal(b"new").expect("seal");
            assert!(b.open(&fresh).is_some());
        }
        assert!(b.open(&stale).is_none());
    }

    #[test]
    fn reordering_inside_the_window_is_accepted_once() {
        let (mut a, mut b) = pair();
        let p0 = a.seal(b"0").expect("seal");
        let p1 = a.seal(b"1").expect("seal");
        assert!(b.open(&p1).is_some());
        assert!(b.open(&p0).is_some(), "an earlier id inside the window is fine");
        assert!(b.open(&p0).is_none(), "but only once");
    }

    #[test]
    fn a_tampered_packet_is_refused() {
        let (mut a, mut b) = pair();
        let mut packet = a.seal(b"hello").expect("seal");
        let last = packet.len() - 1;
        packet[last] ^= 0x01;
        assert!(b.open(&packet).is_none());
    }

    #[test]
    fn a_short_packet_is_refused() {
        let (_, mut b) = pair();
        assert!(b.open(&[0u8; 7]).is_none());
    }
}
