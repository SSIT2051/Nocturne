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
