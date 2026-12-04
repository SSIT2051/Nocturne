//! Transactions and their signatures.

use nocturne_crypto::hash::{hash_domain, hash_parts};
use nocturne_crypto::{identity, Address, Identity, PaymentVoucher, VoucherAck};
use nocturne_tunnel::Receipt;
use serde::{Deserialize, Serialize};

use crate::error::ChainError;
use crate::params::{Region, CHAIN_ID};

/// What a transaction does.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum TxKind {
    /// Move tokens.
    Transfer { to: Address, amount: u64 },
    /// Lock tokens as validator stake.
    Stake { amount: u64 },
    /// Begin unbonding staked tokens.
    Unstake { amount: u64 },
    /// Advertise a relay endpoint, price and pinning keys.
    RegisterRelay {
        endpoint: String,
        price_per_mb: u64,
        capacity_mbps: u32,
        /// Ed25519 public key, must derive to the sender address.
        identity_key: [u8; 32],
        /// X25519 static public key used by the handshake.
        static_key: [u8; 32],
        /// Community or premium region.
        region: Region,
    },
    /// Claim relay earnings with a countersigned receipt.
    ClaimRelay { receipt: Receipt },
    /// Lock tokens behind a relay to raise its selection weight.
    ///
    /// Boosters are paid a share of the uplift the boost creates, so the lock is
    /// an investment in capacity people actually want, not a donation.
    Boost { relay: Address, amount: u64 },
    /// Reserve bandwidth from a relay for the coming epoch at a price ceiling.
    ///
    /// Bids are what price bandwidth: the chain clears them against advertised
    /// capacity, so the price of a mebibyte is discovered rather than set.
    Bid {
        relay: Address,
        price_per_mb: u64,
        size_mb: u64,
    },
    /// Lock a deposit for a paid (Tier-2) tunnel to one relay.
    OpenChannel {
        relay: Address,
        region: Region,
        deposit: u64,
        duration_epochs: u64,
    },
    /// Settle the latest cumulative voucher against a channel.
    SettleChannel {
        channel_id: [u8; 32],
        voucher: PaymentVoucher,
    },
    /// Close a channel and refund whatever the relay did not settle.
    CloseChannel { channel_id: [u8; 32] },
    /// Prove relay equivocation with two conflicting acknowledgements.
    SlashRelay { proof: FraudProof },
    /// Validator-measured latency and region attestation for a relay.
    RecordProbe {
        relay: Address,
        region: Region,
        rtt_ms: u32,
        epoch: u64,
    },
    /// Challenge a geo probe during its challenge window.
    ChallengeProbe {
        relay: Address,
        epoch: u64,
        observed_rtt_ms: u32,
    },
}

/// Two relay acknowledgements for the same channel and sequence but different
/// voucher ids. A relay can only produce this by equivocating.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FraudProof {
    pub ack_a: VoucherAck,
    pub ack_b: VoucherAck,
}

/// An unsigned transaction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tx {
    /// Chain the transaction is valid on.
    pub chain_id: u32,
    /// Sender's next sequence number.
    pub nonce: u64,
    /// Fee paid to the block proposer.
    pub fee: u64,
    /// The action.
    pub kind: TxKind,
}

impl Tx {
    /// Build a transaction for this chain.
    pub fn new(nonce: u64, fee: u64, kind: TxKind) -> Self {
        Self {
            chain_id: CHAIN_ID,
            nonce,
            fee,
            kind,
        }
    }

    /// The digest the sender signs.
    pub fn signing_message(&self) -> [u8; 32] {
        let body = bincode::serialize(self).expect("transaction is serializable");
        hash_domain("nocturne/tx", &body)
    }

    /// Tokens moved out of the sender's balance (excluding the fee).
    pub fn transfer_value(&self) -> u64 {
        match &self.kind {
            TxKind::Transfer { amount, .. } | TxKind::Stake { amount } => *amount,
            TxKind::Boost { amount, .. } => *amount,
            TxKind::Bid {
                price_per_mb,
                size_mb,
                ..
            } => price_per_mb.saturating_mul(*size_mb),
            TxKind::OpenChannel { deposit, .. } => *deposit,
            _ => 0,
        }
    }
}

/// A signed transaction.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignedTx {
    /// The transaction.
    pub tx: Tx,
    /// Sender Ed25519 public key.
    pub signer: [u8; 32],
    /// Signature over [`Tx::signing_message`].
    #[serde(with = "nocturne_crypto::serde64")]
    pub signature: [u8; 64],
}

impl SignedTx {
    /// Sign a transaction.
    pub fn sign(tx: Tx, identity: &Identity) -> Self {
        let signature = identity.sign_bytes(&tx.signing_message());
        Self {
            tx,
            signer: identity.public_key(),
            signature,
        }
    }

    /// Sender address, derived from the signing key.
    pub fn sender(&self) -> Address {
        Address::from_public_key(&self.signer)
    }

    /// Verify the signature and return the sender address.
    pub fn verify(&self) -> Result<Address, ChainError> {
        identity::verify(&self.signer, &self.tx.signing_message(), &self.signature)
            .map_err(|_| ChainError::BadSignature)?;
        Ok(self.sender())
    }

    /// Stable hash used in the block's transaction root.
    pub fn hash(&self) -> [u8; 32] {
        let body = bincode::serialize(self).expect("transaction is serializable");
        hash_domain("nocturne/signed-tx", &body)
    }

    /// A short label for logs and RPC.
    pub fn label(&self) -> String {
        let body = bincode::serialize(&self.tx).expect("transaction is serializable");
        hex::encode(&hash_parts("nocturne/tx-label", &[&body])[..8])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_roundtrip() {
        let id = Identity::generate();
        let tx = Tx::new(
            0,
            10,
            TxKind::Transfer {
                to: Address::from_public_key(&[9u8; 32]),
                amount: 100,
            },
        );
        let signed = SignedTx::sign(tx, &id);
        assert_eq!(signed.verify().unwrap(), id.address());
        assert_eq!(signed.sender(), id.address());
    }

    #[test]
    fn tampering_breaks_the_signature() {
        let id = Identity::generate();
        let tx = Tx::new(
            0,
            10,
            TxKind::Transfer {
                to: Address::ZERO,
                amount: 100,
            },
        );
        let mut signed = SignedTx::sign(tx, &id);
        if let TxKind::Transfer { amount, .. } = &mut signed.tx.kind {
            *amount = 1_000;
        }
        assert!(signed.verify().is_err());
    }

    #[test]
    fn chain_id_is_part_of_the_signature() {
        let id = Identity::generate();
        let mut tx = Tx::new(0, 1, TxKind::Stake { amount: 5 });
        let signed = SignedTx::sign(tx.clone(), &id);
        tx.chain_id = 1;
        assert_ne!(signed.tx.signing_message(), tx.signing_message());
    }

    #[test]
    fn hashes_are_stable() {
        let id = Identity::generate();
        let tx = Tx::new(3, 1, TxKind::Stake { amount: 5 });
        let a = SignedTx::sign(tx.clone(), &id);
        let b = SignedTx::sign(tx, &id);
        assert_eq!(a.hash(), b.hash());
    }
}
