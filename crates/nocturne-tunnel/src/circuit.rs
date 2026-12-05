//! Circuit planning for multi-hop routes.
//!
//! A circuit is an ordered list of relays. The first hop sees the client,
//! the last sees the destination, and no single hop sees both. Selection is
//! deterministic given a seed so a failure can be reproduced, and it never
//! picks the same relay or endpoint twice.

use std::net::SocketAddr;

use nocturne_crypto::Address;

/// One leg of a circuit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    pub relay: Address,
    pub endpoint: SocketAddr,
}

/// An ordered route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Circuit {
    pub hops: Vec<Hop>,
}

/// Plan a circuit of `length` hops from `relays`.
///
/// `exclude` drops a relay from consideration, normally our own. Returns
/// `None` when there are not enough distinct relays or endpoints, rather
/// than building a circuit that repeats a hop.
pub fn plan(
    relays: &[(Address, SocketAddr)],
    length: usize,
    seed: u64,
    exclude: Option<Address>,
) -> Option<Circuit> {
    if length == 0 {
        return None;
    }
    let mut candidates: Vec<(Address, SocketAddr, [u8; 32])> = relays
        .iter()
        .filter(|(relay, _)| Some(*relay) != exclude)
        .map(|(relay, endpoint)| {
            let mut material = Vec::new();
            material.extend_from_slice(&seed.to_le_bytes());
            material.extend_from_slice(relay.as_bytes());
            material.extend_from_slice(endpoint.to_string().as_bytes());
            let key = nocturne_crypto::hash(&material);
            (*relay, *endpoint, key)
        })
        .collect();
    candidates.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));

    let mut hops: Vec<Hop> = Vec::with_capacity(length);
    for (relay, endpoint, _) in candidates {
        if hops.iter().any(|h| h.relay == relay || h.endpoint == endpoint) {
            continue;
        }
        hops.push(Hop { relay, endpoint });
        if hops.len() == length {
            return Some(Circuit { hops });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(byte: u8, port: u16) -> (Address, SocketAddr) {
        (
            Address::from_public_key(&[byte; 32]),
            SocketAddr::from(([10, 0, 0, byte], port)),
        )
    }

    fn relays(n: u8) -> Vec<(Address, SocketAddr)> {
        (1..=n).map(|i| relay(i, 9000 + i as u16)).collect()
    }

    #[test]
    fn a_circuit_has_the_requested_length_with_distinct_hops() {
        let circuit = plan(&relays(5), 3, 7, None).expect("circuit");
        assert_eq!(circuit.hops.len(), 3);
        let mut seen = std::collections::BTreeSet::new();
        for hop in &circuit.hops {
            assert!(seen.insert(hop.relay), "duplicate relay");
        }
    }

    #[test]
    fn too_few_relays_is_a_refusal_not_a_short_circuit() {
        assert!(plan(&relays(2), 3, 7, None).is_none());
    }

    #[test]
    fn the_excluded_relay_never_appears() {
        let list = relays(4);
        let me = list[0].0;
        let circuit = plan(&list, 3, 7, Some(me)).expect("circuit");
        assert!(circuit.hops.iter().all(|h| h.relay != me));
    }

    #[test]
    fn the_same_seed_gives_the_same_route() {
        let list = relays(6);
        let a = plan(&list, 3, 42, None).expect("a");
        let b = plan(&list, 3, 42, None).expect("b");
        assert_eq!(a, b);
    }

    #[test]
    fn different_seeds_give_a_spread_of_routes() {
        // A single pair of seeds can collide by chance, so compare the set of
        // routes over many seeds instead of asserting one inequality.
        let list = relays(6);
        let mut routes = std::collections::BTreeSet::new();
        for seed in 0..32u64 {
            if let Some(circuit) = plan(&list, 2, seed, None) {
                routes.insert(circuit.hops.iter().map(|h| h.relay).collect::<Vec<_>>());
            }
        }
        assert!(routes.len() > 1, "selection is too rigid to hide a route");
    }

    #[test]
    fn a_zero_length_circuit_is_refused() {
        assert!(plan(&relays(3), 0, 1, None).is_none());
    }
}

/// A hop's static key, paired with the address the client routes to.
#[derive(Debug, Clone)]
pub struct HopKey {
    pub relay: Address,
    pub key: nocturne_crypto::StaticPublicKey,
}

fn hop_key(secret: &[u8; 32], peer: &nocturne_crypto::StaticPublicKey) -> Option<[u8; 32]> {
    let dh = nocturne_crypto::identity::ephemeral_dh(secret, peer).ok()?;
    let mut material = Vec::with_capacity(64);
    material.extend_from_slice(b"nocturne/onion");
    material.extend_from_slice(&dh);
    Some(nocturne_crypto::hash(&material))
}

fn frame(next: Option<&Address>, inner: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 20 + inner.len());
    match next {
        Some(address) => {
            out.push(1);
            out.extend_from_slice(address.as_bytes());
        }
        None => out.push(0),
    }
    out.extend_from_slice(inner);
    out
}

/// Parse a peeled frame into the next hop and the remaining bytes.
pub fn unframe(bytes: &[u8]) -> Option<(Option<Address>, &[u8])> {
    match bytes.first()? {
        0 => Some((None, &bytes[1..])),
        1 if bytes.len() >= 21 => {
            let mut raw = [0u8; 20];
            raw.copy_from_slice(&bytes[1..21]);
            Some((Some(Address::from_bytes(raw)), &bytes[21..]))
        }
        _ => None,
    }
}

/// Wrap `payload` in one layer per hop, outermost first hop last.
pub fn seal(hops: &[HopKey], payload: &[u8], secret: &[u8; 32]) -> Option<Vec<u8>> {
    if hops.is_empty() {
        return None;
    }
    let nonce = nocturne_crypto::aead::nonce(0, 0);
    let (ephemeral_secret, ephemeral_public) = nocturne_crypto::identity::ephemeral_keypair();
    let mut inner = payload.to_vec();
    for i in (0..hops.len()).rev() {
        let next = hops.get(i + 1).map(|h| h.relay);
        let key = hop_key(&ephemeral_secret, &hops[i].key)?;
        let body = frame(next.as_ref(), &inner);
        let sealed = nocturne_crypto::aead::seal(&key, &nonce, b"", &body).ok()?;
        let mut layer = Vec::with_capacity(32 + sealed.len());
        layer.extend_from_slice(&ephemeral_public);
        layer.extend_from_slice(&sealed);
        inner = layer;
    }
    Some(inner)
}

/// Remove one layer with a hop's secret key.
pub fn peel(secret: &[u8; 32], layer: &[u8]) -> Option<(Option<Address>, Vec<u8>)> {
    if layer.len() < 33 {
        return None;
    }
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&layer[..32]);
    let ephemeral_public = raw;
    let key = hop_key(secret, &ephemeral_public)?;
    let nonce = nocturne_crypto::aead::nonce(0, 0);
    let body = nocturne_crypto::aead::open(&key, &nonce, b"", &layer[32..]).ok()?;
    let (next, inner) = unframe(&body)?;
    Some((next, inner.to_vec()))
}

#[cfg(test)]
mod onion_tests {
    use super::*;
    use nocturne_crypto::StaticKey;

    fn hops(n: usize) -> (Vec<HopKey>, Vec<StaticKey>) {
        let mut keys = Vec::new();
        let mut secrets = Vec::new();
        for i in 0..n {
            let secret = StaticKey::from_bytes([(i as u8) + 1; 32]);
            keys.push(HopKey {
                relay: Address::from_public_key(&secret.public_key()),
                key: secret.public_key(),
            });
            secrets.push(secret);
        }
        (keys, secrets)
    }

    #[test]
    fn each_hop_learns_only_the_next_one() {
        let (keys, secrets) = hops(3);
        let client = [99u8; 32];
        let payload = b"GET /secret HTTP/1.1";
        let mut layer = seal(&keys, payload, &client).expect("seal");
        assert!(!layer.windows(payload.len()).any(|w| w == payload), "payload visible");

        let (next, inner) = peel(&secrets[0].to_bytes(), &layer).expect("hop 1");
        assert_eq!(next, Some(keys[1].relay));
        layer = inner;

        let (next, inner) = peel(&secrets[1].to_bytes(), &layer).expect("hop 2");
        assert_eq!(next, Some(keys[2].relay));
        layer = inner;

        let (next, inner) = peel(&secrets[2].to_bytes(), &layer).expect("hop 3");
        assert_eq!(next, None, "the exit has no next hop");
        assert_eq!(inner, payload);
    }

    #[test]
    fn the_entry_cannot_peel_a_later_layer() {
        let (keys, secrets) = hops(3);
        let layer = seal(&keys, b"payload", &[99u8; 32]).expect("seal");
        let (_, inner) = peel(&secrets[0].to_bytes(), &layer).expect("hop 1");
        assert!(peel(&secrets[0].to_bytes(), &inner).is_none(), "entry opened hop 2");
    }

    #[test]
    fn an_empty_circuit_cannot_be_sealed() {
        assert!(seal(&[], b"payload", &[1u8; 32]).is_none());
    }
}
