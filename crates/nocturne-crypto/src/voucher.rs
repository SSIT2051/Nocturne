//! Cumulative payment vouchers for escrow-backed tunnel sessions.
//!
//! A voucher is signed by the *client* and acknowledges bytes that the client
//! itself counted. The relay cannot inflate a voucher, because the client
//! refuses to sign a cumulative byte count that differs from its own counter.
//! The relay countersigns an acknowledgement so that two conflicting
//! acknowledgements for the same sequence number are proof of equivocation.

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::hash::{hash_domain, hash_parts};
use crate::{identity, Identity};

/// Voucher format version.
pub const VOUCHER_VERSION: u16 = 1;
/// Bytes in one billing megabyte, matching [`crate::receipt::BYTES_PER_MB`].
pub const BYTES_PER_MB: u64 = 1_048_576;

/// A cumulative, client-signed statement of metered bytes and the amount owed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentVoucher {
    /// Format version.
    pub version: u16,
    /// Escrow channel this voucher draws from.
    pub channel_id: [u8; 32],
    /// Session identifier from the handshake.
    pub session_id: [u8; 32],
    /// Billing epoch the session belongs to.
    pub epoch: u64,
    /// Strictly increasing sequence number within the channel.
    pub seq: u64,
    /// Cumulative bytes the client sent towards the destination.
    pub bytes_up: u64,
    /// Cumulative bytes the destination sent back to the client.
    pub bytes_down: u64,
    /// Cumulative amount owed, in base units.
    pub amount: u128,
    /// Client address.
    pub client: Address,
    /// Relay address.
    pub relay: Address,
    /// Client Ed25519 public key.
    pub client_pubkey: [u8; 32],
    /// Client signature over [`PaymentVoucher::signing_message`].
    #[serde(with = "crate::serde64")]
    pub client_sig: [u8; 64],
}

impl PaymentVoucher {
    /// The message the client signs.
    pub fn signing_message(&self) -> [u8; 32] {
        hash_parts(
            "NOCT_VOUCHER_V1",
            &[
                &self.version.to_le_bytes(),
                &self.channel_id,
                &self.session_id,
                &self.epoch.to_le_bytes(),
                &self.seq.to_le_bytes(),
                &self.bytes_up.to_le_bytes(),
                &self.bytes_down.to_le_bytes(),
                &self.amount.to_le_bytes(),
                self.client.as_bytes(),
                self.relay.as_bytes(),
                &self.client_pubkey,
            ],
        )
    }

    /// Stable identifier used for acknowledgement and fraud proofs.
    pub fn id(&self) -> [u8; 32] {
        hash_domain("NOCT_VOUCHER_ID_V1", &self.signing_message())
    }

    /// Total metered bytes.
    pub fn total_bytes(&self) -> u64 {
        self.bytes_up.saturating_add(self.bytes_down)
    }

    /// Sign as the client.
    pub fn sign_client(&mut self, identity: &Identity) {
        self.client = identity.address();
        self.client_pubkey = identity.public_key();
        self.client_sig = identity.sign_bytes(&self.signing_message());
    }

    /// Check the client signature and key binding.
    pub fn verify_client(&self) -> Result<(), String> {
        if Address::from_public_key(&self.client_pubkey) != self.client {
            return Err("client public key does not match client address".into());
        }
        identity::verify(
            &self.client_pubkey,
            &self.signing_message(),
            &self.client_sig,
        )
        .map_err(|_| "client voucher signature is invalid".to_string())
    }

    /// Validate a voucher a client is about to countersign against its own
    /// counters. A relay that presents a different byte count is rejected
    /// before the client signs anything.
    pub fn check_against(
        &self,
        bytes_up: u64,
        bytes_down: u64,
        price_per_mb: u64,
    ) -> Result<(), String> {
        if self.bytes_up != bytes_up || self.bytes_down != bytes_down {
            return Err("voucher does not match the client's byte counters".into());
        }
        self.validate(price_per_mb)
    }

    /// Full validation, including that `amount` matches `bytes` at `price_per_mb`.
    pub fn validate(&self, price_per_mb: u64) -> Result<(), String> {
        if self.version != VOUCHER_VERSION {
            return Err(format!("unsupported voucher version {}", self.version));
        }
        if self.client == self.relay {
            return Err("voucher client and relay must differ".into());
        }
        if self.amount != expected_amount(self.total_bytes(), price_per_mb) {
            return Err("voucher amount does not match metered bytes".into());
        }
        self.verify_client()
    }
}

/// The amount owed for `bytes` at `price_per_mb`, rounded up to whole MiB.
pub fn expected_amount(bytes: u64, price_per_mb: u64) -> u128 {
    let mb = (bytes as u128).div_ceil(BYTES_PER_MB as u128);
    mb.saturating_mul(price_per_mb as u128)
}

/// A relay acknowledgement of a voucher. Two acks with the same channel and
/// sequence but different voucher ids prove relay equivocation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoucherAck {
    /// Escrow channel.
    pub channel_id: [u8; 32],
    /// Sequence number being acknowledged.
    pub seq: u64,
    /// Identifier of the voucher that was acknowledged.
    pub voucher_id: [u8; 32],
    /// Relay address.
    pub relay: Address,
    /// Relay Ed25519 public key.
    pub relay_pubkey: [u8; 32],
    /// Relay signature over [`VoucherAck::signing_message`].
    #[serde(with = "crate::serde64")]
    pub relay_sig: [u8; 64],
}

impl VoucherAck {
    /// The message the relay signs.
    pub fn signing_message(&self) -> [u8; 32] {
        hash_parts(
            "NOCT_VOUCHER_ACK_V1",
            &[
                &self.channel_id,
                &self.seq.to_le_bytes(),
                &self.voucher_id,
                self.relay.as_bytes(),
                &self.relay_pubkey,
            ],
        )
    }

    /// Sign as the relay.
    pub fn sign_relay(&mut self, identity: &Identity) {
        self.relay = identity.address();
        self.relay_pubkey = identity.public_key();
        self.relay_sig = identity.sign_bytes(&self.signing_message());
    }

    /// Check the relay signature and key binding.
    pub fn verify_relay(&self) -> Result<(), String> {
        if Address::from_public_key(&self.relay_pubkey) != self.relay {
            return Err("relay public key does not match relay address".into());
        }
        identity::verify(&self.relay_pubkey, &self.signing_message(), &self.relay_sig)
            .map_err(|_| "relay acknowledgement signature is invalid".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voucher(client: &Identity, relay: &Identity) -> PaymentVoucher {
        let mut v = PaymentVoucher {
            version: VOUCHER_VERSION,
            channel_id: [3u8; 32],
            session_id: [4u8; 32],
            epoch: 9,
            seq: 1,
            bytes_up: 2_000_000,
            bytes_down: 4_000_000,
            amount: expected_amount(6_000_000, 500),
            client: client.address(),
            relay: relay.address(),
            client_pubkey: client.public_key(),
            client_sig: [0u8; 64],
        };
        v.sign_client(client);
        v
    }

    #[test]
    fn voucher_roundtrips_and_verifies() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let v = voucher(&client, &relay);
        v.validate(500).unwrap();
        let bytes = bincode::serialize(&v).unwrap();
        let back: PaymentVoucher = bincode::deserialize(&bytes).unwrap();
        assert_eq!(v, back);
        back.validate(500).unwrap();
    }

    #[test]
    fn client_rejects_inflated_voucher() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let v = voucher(&client, &relay);
        assert!(v.check_against(v.bytes_up + 1, v.bytes_down, 500).is_err());
        assert!(v.check_against(v.bytes_up, v.bytes_down + 1, 500).is_err());
        v.check_against(v.bytes_up, v.bytes_down, 500).unwrap();
    }

    #[test]
    fn voucher_uses_the_exact_domain_and_32_byte_session_id() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let v = voucher(&client, &relay);
        assert_eq!(v.session_id.len(), 32);
        let expected = crate::hash::hash_parts(
            "NOCT_VOUCHER_V1",
            &[
                &v.version.to_le_bytes(),
                &v.channel_id,
                &v.session_id,
                &v.epoch.to_le_bytes(),
                &v.seq.to_le_bytes(),
                &v.bytes_up.to_le_bytes(),
                &v.bytes_down.to_le_bytes(),
                &v.amount.to_le_bytes(),
                v.client.as_bytes(),
                v.relay.as_bytes(),
                &v.client_pubkey,
            ],
        );
        assert_eq!(v.signing_message(), expected);
    }

    #[test]
    fn inflating_bytes_breaks_the_signature() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let mut v = voucher(&client, &relay);
        v.bytes_down += 1;
        assert!(v.verify_client().is_err());
    }

    #[test]
    fn wrong_price_is_rejected() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let v = voucher(&client, &relay);
        assert!(v.validate(501).is_err());
    }

    #[test]
    fn acknowledgements_verify_and_bind() {
        let client = Identity::generate();
        let relay = Identity::generate();
        let v = voucher(&client, &relay);
        let mut ack = VoucherAck {
            channel_id: v.channel_id,
            seq: v.seq,
            voucher_id: v.id(),
            relay: relay.address(),
            relay_pubkey: relay.public_key(),
            relay_sig: [0u8; 64],
        };
        ack.sign_relay(&relay);
        ack.verify_relay().unwrap();
        let mut other = ack.clone();
        other.voucher_id[0] ^= 1;
        assert!(other.verify_relay().is_err());
    }

    #[test]
    fn amount_rounds_up() {
        assert_eq!(expected_amount(0, 100), 0);
        assert_eq!(expected_amount(1, 100), 100);
        assert_eq!(expected_amount(BYTES_PER_MB, 100), 100);
        assert_eq!(expected_amount(BYTES_PER_MB + 1, 100), 200);
    }
}
