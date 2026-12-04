//! Nocturne ledger and consensus.
//!
//! The chain exists to pay relays for real work. Its only unusual feature is
//! the claim transaction: a relay is paid from a reward pool when it presents a
//! receipt countersigned by the client that used it. Everything else is a
//! conventional account based ledger with proof of stake finality.
//!
//! Design constraints:
//!
//! * **Deterministic.** State is an ordered map, arithmetic is checked, and the
//!   state root is a hash of the canonical serialisation. Two nodes that apply
//!   the same blocks agree byte for byte.
//! * **Bounded.** Supply is capped, receipts are single use, claims are capped
//!   per relay per epoch, and blocks have a transaction limit.
//! * **Accountable.** Double signing is slashed. A relay that lies about its
//!   price cannot claim, because the receipt price must equal the registered
//!   price.

#![deny(unsafe_code)]

pub mod block;
pub mod consensus;
pub mod error;
pub mod params;
pub mod state;
pub mod tx;

pub use block::{genesis, Block, BlockHeader, GenesisAccount};
pub use consensus::{select_proposer, Chain, Vote};
pub use error::ChainError;
pub use nocturne_tunnel::Receipt;
pub use params::{
    block_reward, epoch_emission, epoch_emission_cap, epoch_of, Region, CHAIN_ID, EPOCH_BLOCKS,
    MAX_SUPPLY, MIN_RELAY_STAKE, MIN_VALIDATOR_STAKE, PREMIUM_RELAY_STAKE, UNITS_PER_TOKEN,
};
pub use state::{
    channel_id, Account, EscrowChannel, ProbeRecord, RelayInfo, ReputationScore, State,
};
pub use tx::{FraudProof, SignedTx, Tx, TxKind};
