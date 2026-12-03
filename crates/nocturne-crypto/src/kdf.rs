//! HKDF-SHA256 helpers.

use hkdf::Hkdf;
use sha2::Sha256;

/// Expand `ikm` into `len` bytes under `salt` and `info`.
///
/// Panics only when `len` exceeds the HKDF output limit (255 * 32 bytes), which
/// no caller in this workspace approaches.
pub fn hkdf(salt: &[u8], ikm: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    assert!(len <= 255 * 32, "hkdf output too long");
    let hk = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut out = vec![0u8; len];
    hk.expand(info, &mut out).expect("bounded hkdf length");
    out
}

/// Split a 64 byte key stream into two independent 32 byte keys.
pub fn split_key(keys: &[u8]) -> ([u8; 32], [u8; 32]) {
    assert!(keys.len() >= 64, "need at least 64 bytes of key material");
    let mut a = [0u8; 32];
    let mut b = [0u8; 32];
    a.copy_from_slice(&keys[..32]);
    b.copy_from_slice(&keys[32..64]);
    (a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic() {
        assert_eq!(hkdf(b"s", b"i", b"x", 32), hkdf(b"s", b"i", b"x", 32));
    }

    #[test]
    fn salt_info_and_input_all_matter() {
        let base = hkdf(b"s", b"i", b"x", 32);
        assert_ne!(base, hkdf(b"s2", b"i", b"x", 32));
        assert_ne!(base, hkdf(b"s", b"i", b"y", 32));
        assert_ne!(base, hkdf(b"s", b"j", b"x", 32));
    }

    #[test]
    fn output_lengths_are_independent_prefixes() {
        let long = hkdf(b"s", b"i", b"x", 64);
        let short = hkdf(b"s", b"i", b"x", 32);
        assert_eq!(&long[..32], &short[..]);
    }

    #[test]
    fn split_produces_distinct_keys() {
        let (a, b) = split_key(&hkdf(b"s", b"i", b"x", 64));
        assert_ne!(a, b);
    }
}
