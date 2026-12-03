//! ChaCha20-Poly1305 with a counter-derived nonce.
//!
//! Nocturne tunnels are ordered streams, so a strict monotonic counter is the
//! simplest nonce scheme that is also the safest: a nonce is never reused, and
//! a replayed frame is rejected because its counter is not the expected next
//! value. `direction` is mixed in so that the two halves of a session can, in
//! a pinch, share a key without ever producing the same nonce.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key};

use crate::{CryptoError, Result};

/// AEAD key length in bytes.
pub const KEY_LEN: usize = 32;
/// AEAD nonce length in bytes.
pub const NONCE_LEN: usize = 12;
/// Poly1305 tag length in bytes.
pub const TAG_LEN: usize = 16;

/// A 96 bit nonce.
pub type Nonce = [u8; NONCE_LEN];

/// Build a nonce from a frame counter and a direction tag.
///
/// Layout: `counter_le(8) || direction(1) || 0(3)`.
pub fn nonce(counter: u64, direction: u8) -> Nonce {
    let mut n = [0u8; NONCE_LEN];
    n[..8].copy_from_slice(&counter.to_le_bytes());
    n[8] = direction;
    n
}

/// Encrypt `plaintext`, returning `ciphertext || tag`.
pub fn seal(key: &[u8; KEY_LEN], nonce: &Nonce, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .encrypt(
            nonce.into(),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| CryptoError::AuthFailed)
}

/// Decrypt and authenticate a `ciphertext || tag` buffer.
pub fn open(key: &[u8; KEY_LEN], nonce: &Nonce, aad: &[u8], ciphertext: &[u8]) -> Result<Vec<u8>> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .decrypt(
            nonce.into(),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| CryptoError::AuthFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> [u8; KEY_LEN] {
        [7u8; KEY_LEN]
    }

    #[test]
    fn roundtrip() {
        let n = nonce(1, 0);
        let ct = seal(&key(), &n, b"hdr", b"hello world").unwrap();
        assert_eq!(open(&key(), &n, b"hdr", &ct).unwrap(), b"hello world");
    }

    #[test]
    fn tampering_is_detected() {
        let n = nonce(1, 0);
        let mut ct = seal(&key(), &n, b"hdr", b"hello world").unwrap();
        ct[0] ^= 1;
        assert!(open(&key(), &n, b"hdr", &ct).is_err());
    }

    #[test]
    fn wrong_aad_is_detected() {
        let n = nonce(1, 0);
        let ct = seal(&key(), &n, b"hdr", b"hello").unwrap();
        assert!(open(&key(), &n, b"other", &ct).is_err());
    }

    #[test]
    fn nonce_depends_on_counter_and_direction() {
        assert_ne!(nonce(1, 0), nonce(2, 0));
        assert_ne!(nonce(1, 0), nonce(1, 1));
    }

    #[test]
    fn truncation_is_detected() {
        let n = nonce(1, 0);
        let ct = seal(&key(), &n, b"", b"hello").unwrap();
        assert!(open(&key(), &n, b"", &ct[..ct.len() - 1]).is_err());
    }
}
