use md5::Md5;
use sha1::{Digest, Sha1};

const BLOCK: usize = 64;

fn hmac<D: Digest>(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&D::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner_key = [0u8; BLOCK];
    let mut outer_key = [0u8; BLOCK];
    for i in 0..BLOCK {
        inner_key[i] = block[i] ^ 0x36;
        outer_key[i] = block[i] ^ 0x5c;
    }
    let mut inner = D::new();
    Digest::update(&mut inner, inner_key);
    Digest::update(&mut inner, data);
    let inner = inner.finalize();

    let mut outer = D::new();
    Digest::update(&mut outer, outer_key);
    Digest::update(&mut outer, inner);
    outer.finalize().to_vec()
}

/// `P_hash`, the expansion step both halves of the PRF share.
fn p_hash<D: Digest>(secret: &[u8], seed: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 32);
    let mut a = hmac::<D>(secret, seed);
    while out.len() < len {
        let mut input = a.clone();
        input.extend_from_slice(seed);
        out.extend_from_slice(&hmac::<D>(secret, &input));
        a = hmac::<D>(secret, &a);
    }
    out.truncate(len);
    out
}

/// TLS 1.0 PRF: `P_MD5 XOR P_SHA1`.
pub fn prf(secret: &[u8], label: &[u8], seed: &[u8], len: usize) -> Vec<u8> {
    let mut label_seed = label.to_vec();
    label_seed.extend_from_slice(seed);
    let md5 = p_hash::<Md5>(secret, &label_seed, len);
    let sha1 = p_hash::<Sha1>(secret, &label_seed, len);
    md5.iter().zip(sha1.iter()).map(|(a, b)| a ^ b).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn hmac_sha1_matches_rfc_2202() {
        // RFC 2202, test case 1.
        assert_eq!(
            hex(&hmac::<Sha1>(&[0x0b; 20], b"Hi There")),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
    }

    #[test]
    fn p_hash_is_a_prefix_of_a_longer_expansion() {
        let short = p_hash::<Sha1>(b"secret", b"seed", 16);
        let long = p_hash::<Sha1>(b"secret", b"seed", 64);
        assert_eq!(short, long[..16]);
    }

    #[test]
    fn the_prf_has_the_requested_length() {
        assert_eq!(prf(b"master", b"label", b"seed", 48).len(), 48);
        assert_eq!(prf(b"master", b"label", b"seed", 256).len(), 256);
    }

    #[test]
    fn the_label_and_seed_both_matter() {
        let base = prf(b"master", b"label", b"seed", 32);
        assert_ne!(base, prf(b"master", b"other", b"seed", 32));
        assert_ne!(base, prf(b"master", b"label", b"other", 32));
        assert_ne!(base, prf(b"other", b"label", b"seed", 32));
    }

    #[test]
    fn the_prf_is_deterministic() {
        assert_eq!(
            prf(b"master", b"label", b"seed", 48),
            prf(b"master", b"label", b"seed", 48)
        );
    }

    #[test]
    fn md5_and_sha1_halves_actually_differ() {
        // If the XOR folded equal halves together the PRF would be weaker
        // than the construction claims; check the halves are not identical.
        let label_seed = [b"label".as_slice(), b"seed".as_slice()].concat();
        let md5 = p_hash::<Md5>(b"master", &label_seed, 32);
        let sha1 = p_hash::<Sha1>(b"master", &label_seed, 32);
        assert_ne!(md5, sha1);
    }
}
