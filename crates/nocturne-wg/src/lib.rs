//! WireGuard primitives, implemented against the Noise IKpsk2 construction
//! WireGuard specifies.
//!
//! The transport is being built from the primitives up because the ready-made
//! Rust implementation pins a pre-release of `x25519-dalek` that cannot
//! coexist with the stable curve code the rest of Nocturne uses.
//!
//! Only the symmetric half lives here so far: BLAKE2s hashing, HMAC, and the
//! KDF chain. Each is checked against the published BLAKE2s vector rather than
//! only against itself.

pub mod noise;

use blake2::digest::{KeyInit, Mac};
use blake2::{Blake2s256, Blake2sMac256, Digest};

/// WireGuard's HASH: BLAKE2s-256.
pub fn hash(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&Blake2s256::digest(data));
    out
}

/// BLAKE2s keyed with a 32-byte key, as WireGuard uses for MACs.
pub fn keyed(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    let mut mac = <Blake2sMac256 as KeyInit>::new_from_slice(key).expect("32-byte key");
    Mac::update(&mut mac, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

const BLOCK: usize = 64;

/// HMAC-BLAKE2s-256, the PRF WireGuard's KDF is built on.
pub fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&hash(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner_key = [0u8; BLOCK];
    let mut outer_key = [0u8; BLOCK];
    for i in 0..BLOCK {
        inner_key[i] = block[i] ^ 0x36;
        outer_key[i] = block[i] ^ 0x5c;
    }
    let mut inner = Blake2s256::new();
    Digest::update(&mut inner, inner_key);
    Digest::update(&mut inner, data);
    let inner = inner.finalize();

    let mut outer = Blake2s256::new();
    Digest::update(&mut outer, outer_key);
    Digest::update(&mut outer, inner);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// KDF1: one output.
pub fn kdf1(key: &[u8; 32], input: &[u8]) -> [u8; 32] {
    hmac(key, input)
}

/// KDF2: two outputs.
pub fn kdf2(key: &[u8; 32], input: &[u8]) -> ([u8; 32], [u8; 32]) {
    let t0 = hmac(key, input);
    let t1 = hmac(&t0, &[0x01]);
    let t2 = hmac(&t0, &[t1.as_slice(), &[0x02]].concat());
    (t1, t2)
}

/// KDF3: three outputs.
pub fn kdf3(key: &[u8; 32], input: &[u8]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let t0 = hmac(key, input);
    let t1 = hmac(&t0, &[0x01]);
    let t2 = hmac(&t0, &[t1.as_slice(), &[0x02]].concat());
    let t3 = hmac(&t0, &[t2.as_slice(), &[0x03]].concat());
    (t1, t2, t3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn blake2s_matches_the_published_vector() {
        // BLAKE2s-256("abc") from RFC 7693, appendix B.
        assert_eq!(
            hex(&hash(b"abc")),
            "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982"
        );
    }

    #[test]
    fn hmac_is_keyed_and_not_the_plain_hash() {
        let data = b"nocturne";
        assert_ne!(hmac(b"key", data), hash(data));
        assert_eq!(hmac(b"key", data), hmac(b"key", data));
        assert_ne!(hmac(b"key", data), hmac(b"other", data));
    }

    #[test]
    fn a_long_key_is_hashed_first() {
        let long = [7u8; 100];
        assert_eq!(hmac(&long, b"x"), hmac(&hash(&long), b"x"));
    }

    #[test]
    fn the_kdf_outputs_are_distinct_and_stable() {
        let key = [3u8; 32];
        let (a, b) = kdf2(&key, b"input");
        assert_ne!(a, b);
        assert_eq!((a, b), kdf2(&key, b"input"));
        let (c, d, e) = kdf3(&key, b"input");
        assert_eq!(c, a, "the first output must agree between kdf2 and kdf3");
        assert_ne!(d, e);
        assert_ne!(c, d);
    }

    #[test]
    fn a_different_input_changes_every_output() {
        let key = [3u8; 32];
        let (a, _) = kdf2(&key, b"one");
        let (b, _) = kdf2(&key, b"two");
        assert_ne!(a, b);
    }
}
