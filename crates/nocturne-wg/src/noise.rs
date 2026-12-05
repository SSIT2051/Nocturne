//! The Noise IK chaining state WireGuard's handshake runs on.
//!
//! Two values travel through the whole handshake: the chaining key `ck` and
//! the transcript hash `h`. Every message mixes into both, so a single altered
//! byte invalidates every key derived afterwards.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};

use crate::{hash, hmac, kdf2};

/// WireGuard's construction name, hashed to seed the transcript.
pub const CONSTRUCTION: &[u8] = b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";

/// Chaining key and transcript hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noise {
    pub ck: [u8; 32],
    pub h: [u8; 32],
    counter: u64,
}

impl Noise {
    pub fn new() -> Self {
        let ck = hash(CONSTRUCTION);
        let h = hash(&[ck.as_slice(), b"WireGuard v1 zx2c4 Jason@zx2c4.com"].concat());
        Self { ck, h, counter: 0 }
    }

    /// Absorb public data into the transcript.
    pub fn mix_hash(&mut self, data: &[u8]) {
        self.h = hash(&[self.h.as_slice(), data].concat());
    }

    /// Derive a new chaining key and one ephemeral key.
    pub fn mix_key(&mut self, input: &[u8]) -> [u8; 32] {
        let (ck, key) = kdf2(&self.ck, input);
        self.ck = ck;
        key
    }

    /// Mix a Diffie-Hellman result into the chaining key.
    pub fn mix_key_dh(&mut self, dh: &[u8]) -> [u8; 32] {
        self.mix_key(dh)
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&self.counter.to_le_bytes());
        self.counter = self.counter.wrapping_add(1);
        nonce
    }

    /// Encrypt with the transcript hash as associated data, then absorb the
    /// ciphertext into the transcript.
    pub fn encrypt_and_hash(&mut self, key: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
        let cipher = ChaCha20Poly1305::new(key.into());
        let nonce = self.nonce();
        let aad = self.h;
        let sealed = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                chacha20poly1305::aead::Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .expect("aead encrypt");
        self.mix_hash(&sealed);
        sealed
    }

    /// Absorb the ciphertext, then decrypt it against the transcript.
    pub fn decrypt_and_hash(&mut self, key: &[u8; 32], ciphertext: &[u8]) -> Option<Vec<u8>> {
        let cipher = ChaCha20Poly1305::new(key.into());
        let nonce = self.nonce();
        let aad = self.h;
        let plain = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                chacha20poly1305::aead::Payload {
                    msg: ciphertext,
                    aad: &aad,
                },
            )
            .ok()?;
        self.mix_hash(ciphertext);
        Some(plain)
    }
}

impl Default for Noise {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transcript_starts_from_the_construction_name() {
        let a = Noise::new();
        let b = Noise::new();
        assert_eq!(a, b);
        assert_ne!(a.h, a.ck);
    }

    #[test]
    fn mixing_changes_the_hash() {
        let mut n = Noise::new();
        let before = n.h;
        n.mix_hash(b"ephemeral");
        assert_ne!(n.h, before);
    }

    #[test]
    fn mixing_a_key_changes_the_chaining_key() {
        let mut n = Noise::new();
        let before = n.ck;
        let k1 = n.mix_key(b"dh");
        let k2 = n.mix_key(b"dh");
        assert_ne!(n.ck, before);
        assert_ne!(k1, k2, "the same input must not yield the same key twice");
    }

    #[test]
    fn two_parties_agree_on_the_transcript() {
        let key = [5u8; 32];
        let mut a = Noise::new();
        let mut b = Noise::new();
        let ct = a.encrypt_and_hash(&key, b"identity");
        assert_eq!(b.decrypt_and_hash(&key, &ct).as_deref(), Some(&b"identity"[..]));
        assert_eq!(a.h, b.h, "transcripts must match after the exchange");
    }

    #[test]
    fn a_tampered_ciphertext_is_refused() {
        let key = [5u8; 32];
        let mut a = Noise::new();
        let mut b = Noise::new();
        let mut ct = a.encrypt_and_hash(&key, b"identity");
        ct[0] ^= 0x01;
        assert!(b.decrypt_and_hash(&key, &ct).is_none());
    }

    #[test]
    fn the_wrong_key_is_refused() {
        let mut a = Noise::new();
        let mut b = Noise::new();
        let ct = a.encrypt_and_hash(&[1u8; 32], b"identity");
        assert!(b.decrypt_and_hash(&[2u8; 32], &ct).is_none());
    }
}
