//! Blocks and the genesis state.

use nocturne_crypto::hash::{hash_domain, merkle_root};
use nocturne_crypto::{identity, Address, Identity};
use serde::{Deserialize, Serialize};

use crate::error::ChainError;
use crate::params::CHAIN_ID;
use crate::state::{Account, State};
use crate::tx::SignedTx;

/// Block header. The header hash commits to all ledger state after the block.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockHeader {
    /// Chain identifier.
    pub chain_id: u32,
    /// Block height.
    pub height: u64,
    /// Hash of the parent block.
    pub prev_hash: [u8; 32],
    /// Proposer supplied unix timestamp.
    pub timestamp: u64,
    /// Address of the validator that produced the block.
    pub proposer: Address,
    /// Merkle root of the transactions.
    pub tx_root: [u8; 32],
    /// Root of the state after applying this block.
    pub state_root: [u8; 32],
    /// Sum of transaction fees.
    pub fee_total: u64,
}

/// A signed block.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Block {
    /// Header.
    pub header: BlockHeader,
    /// Transactions.
    pub txs: Vec<SignedTx>,
    /// Proposer signature over [`Block::signing_message`].
    #[serde(with = "nocturne_crypto::serde64")]
    pub signature: [u8; 64],
}

impl Block {
    /// The block hash.
    pub fn hash(&self) -> [u8; 32] {
        let body = bincode::serialize(&self.header).expect("header is serializable");
        hash_domain("nocturne/block", &body)
    }

    /// What the proposer signs.
    pub fn signing_message(&self) -> [u8; 32] {
        self.hash()
    }

    /// Sign the block as `identity`, setting the proposer address.
    pub fn sign(&mut self, identity: &Identity) {
        self.header.proposer = identity.address();
        self.signature = identity.sign_bytes(&self.signing_message());
    }

    /// Verify the proposer signature.
    pub fn verify_signature(&self, pubkey: &[u8; 32]) -> Result<(), ChainError> {
        identity::verify(pubkey, &self.signing_message(), &self.signature)
            .map_err(|_| ChainError::BadBlockSignature)
    }

    /// Merkle root over the transaction hashes.
    pub fn compute_tx_root(txs: &[SignedTx]) -> [u8; 32] {
        let leaves: Vec<[u8; 32]> = txs.iter().map(|tx| tx.hash()).collect();
        merkle_root(&leaves)
    }
}

/// An account seeded at genesis.
#[derive(Clone, Debug)]
pub struct GenesisAccount {
    /// Account identity.
    pub identity: Identity,
    /// Spendable balance.
    pub balance: u64,
    /// Initial validator stake.
    pub stake: u64,
}

/// Build the genesis state and genesis block.
///
/// `accounts` funds and optionally stakes accounts at height zero. The genesis
/// block carries no transactions and an all-zero signature: it is trusted
/// configuration, not something the network votes on.
pub fn genesis(accounts: &[GenesisAccount], timestamp: u64) -> (State, Block) {
    let mut state = State::new(CHAIN_ID);
    for account in accounts {
        let address = account.identity.address();
        state.accounts.insert(
            address,
            Account {
                pubkey: account.identity.public_key(),
                balance: account.balance as u128,
                stake: account.stake,
                ..Default::default()
            },
        );
        state.total_supply = state
            .total_supply
            .saturating_add(account.balance as u128)
            .saturating_add(account.stake as u128);
        state.total_staked = state.total_staked.saturating_add(account.stake as u128);
    }

    let header = BlockHeader {
        chain_id: CHAIN_ID,
        height: 0,
        prev_hash: [0u8; 32],
        timestamp,
        proposer: Address::ZERO,
        tx_root: Block::compute_tx_root(&[]),
        state_root: state.state_root(),
        fee_total: 0,
    };
    let block = Block {
        header,
        txs: Vec::new(),
        signature: [0u8; 64],
    };
    (state, block)
}
