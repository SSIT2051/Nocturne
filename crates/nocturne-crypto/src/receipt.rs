//! Countersigned bandwidth receipts.
//!
//! A receipt is the bridge between the tunnel and the ledger. The relay signs
//! what it forwarded; the client signs that it agrees. The chain only pays a
//! claim that carries both signatures and a matching public key for each
//! address, so neither side can manufacture usage on its own.

use crate::address::Address;
use crate::hash::{hash_domain, hash_parts};
use crate::{identity, Identity};
use serde::{Deserialize, Serialize};

/// Receipt format version.
pub const RECEIPT_VERSION: u16 = 1;
/// Bytes in one billing megabyte (binary, matching how links are sold).
pub const BYTES_PER_MB: u64 = 1_048_576;

/// A signed statement of relayed bytes for one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// Format version.
    pub version: u16,
    /// Relay address.
    pub relay: Address,
    /// Client address.
    pub client: Address,
    /// Relay Ed25519 public key, needed to check `relay_sig` on chain.
    pub relay_pubkey: [u8; 32],
    /// Client Ed25519 public key, needed to check `client_sig` on chain.
    pub client_pubkey: [u8; 32],
    /// Session identifier from the handshake.
    pub session_id: [u8; 16],
    /// Billing epoch the relay assigned the session to.
    pub epoch: u64,
    /// Bytes the client sent towards the destination.
    pub bytes_up: u64,
    /// Bytes the destination sent back to the client.
    pub bytes_down: u64,
    /// Relay price in the smallest token unit per mebibyte.
    pub price_per_mb: u64,
    /// Unix seconds at which the relay closed the session.
    pub issued_at: u64,
    /// Relay signature over [`Receipt::signing_message`].
    #[serde(with = "crate::serde64")]
    pub relay_sig: [u8; 64],
    /// Client signature over [`Receipt::signing_message`].
    #[serde(with = "crate::serde64")]
    pub client_sig: [u8; 64],
}

impl Receipt {
    /// The message both parties sign.
    ///
    /// The signatures themselves are excluded, which is what allows the client
    /// to sign after the relay.
    pub fn signing_message(&self) -> [u8; 32] {
        hash_parts(
            "nocturne/receipt",
            &[
                &self.version.to_le_bytes(),
                self.relay.as_bytes(),
                self.client.as_bytes(),
                &self.relay_pubkey,
                &self.client_pubkey,
                &self.session_id,
                &self.epoch.to_le_bytes(),
                &self.bytes_up.to_le_bytes(),
                &self.bytes_down.to_le_bytes(),
                &self.price_per_mb.to_le_bytes(),
                &self.issued_at.to_le_bytes(),
            ],
        )
    }

    /// Stable identifier used for replay protection on chain.
    pub fn id(&self) -> [u8; 32] {
        hash_domain("nocturne/receipt-id", &self.signing_message())
    }

    /// Total bytes billed.
    pub fn total_bytes(&self) -> u64 {
        self.bytes_up.saturating_add(self.bytes_down)
    }

    /// Amount owed, rounded up to the next whole mebibyte.
    pub fn amount(&self) -> u64 {
        let mb = self.total_bytes().div_ceil(BYTES_PER_MB);
        mb.saturating_mul(self.price_per_mb)
    }

    /// Sign as the relay.
    pub fn sign_relay(&mut self, identity: &Identity) {
        self.relay = identity.address();
        self.relay_pubkey = identity.public_key();
        self.relay_sig = identity.sign_bytes(&self.signing_message());
    }

    /// Sign as the client.
    pub fn sign_client(&mut self, identity: &Identity) {
        self.client = identity.address();
        self.client_pubkey = identity.public_key();
        self.client_sig = identity.sign_bytes(&self.signing_message());
    }

    /// Check the relay signature.
    pub fn verify_relay(&self) -> Result<(), String> {
        if Address::from_public_key(&self.relay_pubkey) != self.relay {
            return Err("relay public key does not match relay address".into());
        }
        identity::verify(&self.relay_pubkey, &self.signing_message(), &self.relay_sig)
            .map_err(|_| "relay signature is invalid".to_string())
    }

    /// Check the client signature.
    pub fn verify_client(&self) -> Result<(), String> {
        if Address::from_public_key(&self.client_pubkey) != self.client {
            return Err("client public key does not match client address".into());
        }
        identity::verify(
            &self.client_pubkey,
            &self.signing_message(),
            &self.client_sig,
        )
        .map_err(|_| "client signature is invalid".to_string())
    }

    /// Whether both parties have signed.
    pub fn is_complete(&self) -> bool {
        self.relay_sig != [0u8; 64] && self.client_sig != [0u8; 64]
    }

    /// Full validation of a receipt before it can be claimed.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != RECEIPT_VERSION {
            return Err(format!("unsupported receipt version {}", self.version));
        }
        if self.relay == self.client {
            return Err("relay and client must differ".into());
        }
        if self.price_per_mb == 0 {
            return Err("price must be non-zero".into());
        }
        if self.bytes_up.checked_add(self.bytes_down).is_none() {
            return Err("byte counters overflow".into());
        }
        self.verify_relay()?;
        self.verify_client()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(relay: &Identity, client: &Identity) -> Receipt {
        Receipt {
            version: RECEIPT_VERSION,
            relay: relay.address(),
            client: client.address(),
            relay_pubkey: relay.public_key(),
            client_pubkey: client.public_key(),
            session_id: [7u8; 16],
            epoch: 42,
            bytes_up: 1_000_000,
            bytes_down: 3_000_000,
            price_per_mb: 500,
            issued_at: 1_700_000_000,
            relay_sig: [0u8; 64],
            client_sig: [0u8; 64],
        }
    }

    fn signed() -> (Receipt, Identity, Identity) {
        let relay = Identity::generate();
        let client = Identity::generate();
        let mut r = draft(&relay, &client);
        r.sign_relay(&relay);
        r.sign_client(&client);
        (r, relay, client)
    }

    #[test]
    fn both_signatures_validate() {
        let (r, _, _) = signed();
        r.validate().unwrap();
    }

    #[test]
    fn tampering_with_bytes_invalidates_signatures() {
        let (mut r, _, _) = signed();
        r.bytes_down += 1;
        assert!(r.verify_relay().is_err());
        assert!(r.verify_client().is_err());
        assert!(r.validate().is_err());
    }

    #[test]
    fn swapping_the_public_key_is_rejected() {
        let (mut r, _, _) = signed();
        r.relay_pubkey = [9u8; 32];
        assert!(r.validate().is_err());
    }

    #[test]
    fn amount_rounds_up_to_whole_megabytes() {
        let (mut r, _, _) = signed();
        r.bytes_up = 1;
        r.bytes_down = 0;
        r.price_per_mb = 100;
        assert_eq!(r.amount(), 100);
        r.bytes_down = BYTES_PER_MB - 1;
        assert_eq!(r.amount(), 100);
        r.bytes_down = BYTES_PER_MB;
        assert_eq!(r.amount(), 200);
    }

    #[test]
    fn zero_traffic_costs_nothing() {
        let (mut r, _, _) = signed();
        r.bytes_up = 0;
        r.bytes_down = 0;
        assert_eq!(r.amount(), 0);
    }

    #[test]
    fn identifier_is_stable_and_unique_per_content() {
        let (r, _, _) = signed();
        assert_eq!(r.id(), r.id());
        let (mut other, _, _) = signed();
        other.session_id = [8u8; 16];
        assert_ne!(r.id(), other.id());
    }

    #[test]
    fn relay_and_client_must_differ() {
        let relay = Identity::generate();
        let mut r = draft(&relay, &relay);
        r.sign_relay(&relay);
        r.sign_client(&relay);
        assert!(r.validate().is_err());
    }

    #[test]
    fn unsigned_receipt_is_rejected() {
        let relay = Identity::generate();
        let client = Identity::generate();
        let r = draft(&relay, &client);
        assert!(r.validate().is_err());
    }

    #[test]
    fn receipt_survives_bincode_roundtrip() {
        let (r, _, _) = signed();
        let bytes = bincode::serialize(&r).unwrap();
        let back: Receipt = bincode::deserialize(&bytes).unwrap();
        assert_eq!(r, back);
        back.validate().unwrap();
    }
}
