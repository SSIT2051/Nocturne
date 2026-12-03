//! Domain separated hashing and Merkle trees.
//!
//! Every hash that crosses a trust boundary is domain separated so that a
//! digest produced for one purpose can never be replayed as a digest for
//! another. The domain is length prefixed, which keeps `("ab", "c")` and
//! `("a", "bc")` from colliding.

use serde::{Deserialize, Serialize};

/// A 32 byte BLAKE3 digest.
pub type Hash = [u8; 32];

/// Hash a single byte string.
pub fn hash(data: &[u8]) -> Hash {
    *blake3::hash(data).as_bytes()
}

/// Hash `data` under a textual domain label.
///
/// `hash_domain("nocturne/tx", x)` is independent from
/// `hash_domain("nocturne/block", x)` even when `x` is identical.
pub fn hash_domain(domain: &str, data: &[u8]) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(&(domain.len() as u64).to_le_bytes());
    h.update(domain.as_bytes());
    h.update(&(data.len() as u64).to_le_bytes());
    h.update(data);
    *h.finalize().as_bytes()
}

/// Hash several parts as one length-prefixed message.
pub fn hash_parts(domain: &str, parts: &[&[u8]]) -> Hash {
    let mut h = blake3::Hasher::new();
    h.update(&(domain.len() as u64).to_le_bytes());
    h.update(domain.as_bytes());
    for p in parts {
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    *h.finalize().as_bytes()
}

/// Root of a binary Merkle tree over `leaves`.
///
/// Leaves are domain separated with `0x00`, interior nodes with `0x01`, which
/// prevents a second-preimage attack where an interior node is presented as a
/// leaf. An empty tree has the root of the empty string under the tree domain,
/// and an odd node is promoted rather than duplicated, so the tree shape is
/// unambiguous.
pub fn merkle_root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return hash_domain("nocturne/merkle/empty", &[]);
    }
    let mut layer: Vec<Hash> = leaves
        .iter()
        .map(|leaf| {
            let mut buf = [0u8; 33];
            buf[1..].copy_from_slice(leaf);
            hash_domain("nocturne/merkle/leaf", &buf)
        })
        .collect();

    while layer.len() > 1 {
        let mut next = Vec::with_capacity(layer.len().div_ceil(2));
        for pair in layer.chunks(2) {
            match pair {
                [a, b] => {
                    let mut buf = [0u8; 65];
                    buf[0] = 1;
                    buf[1..33].copy_from_slice(a);
                    buf[33..].copy_from_slice(b);
                    next.push(hash_domain("nocturne/merkle/node", &buf));
                }
                [a] => next.push(*a),
                _ => unreachable!(),
            }
        }
        layer = next;
    }
    layer[0]
}

/// Hex helper used by CLI output and RPC payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HashHex(pub Hash);

impl std::fmt::Display for HashHex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", hex::encode(self.0))
    }
}

impl std::str::FromStr for HashHex {
    type Err = crate::CryptoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.strip_prefix("0x").unwrap_or(s);
        let raw = hex::decode(s).map_err(|_| crate::CryptoError::Encoding("hex"))?;
        let arr: [u8; 32] = raw
            .try_into()
            .map_err(|_| crate::CryptoError::Encoding("hash length"))?;
        Ok(HashHex(arr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_independent() {
        assert_ne!(hash_domain("a", b"x"), hash_domain("b", b"x"));
    }

    #[test]
    fn length_prefix_prevents_concatenation_collisions() {
        assert_ne!(
            hash_parts("t", &[b"ab", b"c"]),
            hash_parts("t", &[b"a", b"bc"])
        );
    }

    #[test]
    fn merkle_root_is_order_sensitive() {
        let a = hash(b"a");
        let b = hash(b"b");
        assert_ne!(merkle_root(&[a, b]), merkle_root(&[b, a]));
    }

    #[test]
    fn merkle_root_matches_manual_construction() {
        let leaves = [hash(b"a"), hash(b"b"), hash(b"c")];
        let l0 = {
            let mut buf = [0u8; 33];
            buf[1..].copy_from_slice(&leaves[0]);
            hash_domain("nocturne/merkle/leaf", &buf)
        };
        let l1 = {
            let mut buf = [0u8; 33];
            buf[1..].copy_from_slice(&leaves[1]);
            hash_domain("nocturne/merkle/leaf", &buf)
        };
        let mut node = [0u8; 65];
        node[0] = 1;
        node[1..33].copy_from_slice(&l0);
        node[33..].copy_from_slice(&l1);
        let n01 = hash_domain("nocturne/merkle/node", &node);

        let l2 = {
            let mut buf = [0u8; 33];
            buf[1..].copy_from_slice(&leaves[2]);
            hash_domain("nocturne/merkle/leaf", &buf)
        };
        let mut root_buf = [0u8; 65];
        root_buf[0] = 1;
        root_buf[1..33].copy_from_slice(&n01);
        root_buf[33..].copy_from_slice(&l2);
        let expected = hash_domain("nocturne/merkle/node", &root_buf);
        assert_eq!(merkle_root(&leaves), expected);
    }

    #[test]
    fn empty_merkle_root_is_stable() {
        assert_eq!(merkle_root(&[]), merkle_root(&[]));
    }
}
