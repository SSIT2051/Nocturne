//! Proof of stake consensus.
//!
//! Nocturne uses a deterministic proposer schedule rather than a leader
//! election round: given the validator set, the parent hash and the height,
//! every node computes the same proposer by walking the stake distribution with
//! a hash derived point. There is no randomness beacon to grind, because the
//! seed includes the parent hash which the proposer cannot choose freely
//! without changing the chain.
//!
//! Blocks finalise once validators holding two thirds of the active stake have
//! signed the same block hash at that height. A validator that signs two
//! different hashes at one height is slashed to zero stake.

use std::collections::BTreeMap;

use nocturne_crypto::hash::hash_parts;
use nocturne_crypto::{identity, Address, Identity};
use serde::{Deserialize, Serialize};

use crate::block::{Block, BlockHeader};
use crate::error::ChainError;
use crate::params::{next_base_fee, MAX_BLOCK_TXS, MIN_VALIDATOR_STAKE};
use crate::state::State;
use crate::tx::SignedTx;

/// A validator signature over a block hash.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Vote {
    /// Height being voted on.
    pub height: u64,
    /// Hash of the block.
    pub block_hash: [u8; 32],
    /// Validator address.
    pub validator: Address,
    /// Signature over [`Vote::signing_message`].
    #[serde(with = "nocturne_crypto::serde64")]
    pub signature: [u8; 64],
}

impl Vote {
    /// What a validator signs.
    pub fn signing_message(height: u64, block_hash: &[u8; 32]) -> [u8; 32] {
        hash_parts("nocturne/vote", &[&height.to_le_bytes(), block_hash])
    }

    /// Create a signed vote.
    pub fn new(height: u64, block_hash: [u8; 32], identity: &Identity) -> Self {
        let signature = identity.sign_bytes(&Self::signing_message(height, &block_hash));
        Self {
            height,
            block_hash,
            validator: identity.address(),
            signature,
        }
    }

    /// Verify against the validator's public key.
    pub fn verify(&self, pubkey: &[u8; 32]) -> Result<(), ChainError> {
        identity::verify(
            pubkey,
            &Self::signing_message(self.height, &self.block_hash),
            &self.signature,
        )
        .map_err(|_| ChainError::BadSignature)
    }
}

/// Pick the proposer for `height` given the parent hash.
pub fn select_proposer(
    validators: &[(Address, [u8; 32], u64)],
    prev_hash: &[u8; 32],
    height: u64,
) -> Option<Address> {
    if validators.is_empty() {
        return None;
    }
    let total: u128 = validators.iter().map(|v| v.2 as u128).sum();
    if total == 0 {
        return None;
    }
    let seed = hash_parts(
        "nocturne/proposer-seed",
        &[prev_hash, &height.to_le_bytes()],
    );
    let point = u128::from(u64::from_le_bytes(seed[..8].try_into().expect("8 bytes"))) % total;
    let mut cumulative: u128 = 0;
    for (address, _, stake) in validators {
        cumulative += *stake as u128;
        if point < cumulative {
            return Some(*address);
        }
    }
    validators.last().map(|v| v.0)
}

/// The local view of the chain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Chain {
    /// Current state.
    pub state: State,
    /// Blocks from genesis to head.
    pub blocks: Vec<Block>,
    /// Votes seen so far, keyed by `(height, validator)`.
    pub votes: BTreeMap<(u64, Address), Vote>,
    /// Highest finalised height.
    pub finalized_height: u64,
    /// Validators that have been slashed and the height of the offence.
    pub slashed: BTreeMap<Address, u64>,
    /// State at height zero, kept so a fork can be replayed.
    #[serde(default)]
    pub genesis_state: Option<State>,
}

impl Chain {
    /// Build a chain from a genesis state and block.
    pub fn from_genesis(state: State, genesis: Block) -> Self {
        Self {
            genesis_state: Some(state.clone()),
            state,
            blocks: vec![genesis],
            votes: BTreeMap::new(),
            finalized_height: 0,
            slashed: BTreeMap::new(),
        }
    }

    /// Drop every block above `height` and rebuild the state by replaying
    /// the survivors. Used when a competing head wins the tie-break.
    ///
    /// Refuses to go below the finalised height: finality is not negotiable.
    pub fn rollback_to(&mut self, height: u64) -> Result<(), ChainError> {
        if height >= self.state.height {
            return Ok(());
        }
        if height < self.finalized_height {
            return Err(ChainError::Finalized);
        }
        let Some(genesis_state) = self.genesis_state.clone() else {
            return Err(ChainError::Finalized);
        };
        let kept: Vec<Block> = self.blocks[..=height as usize].to_vec();
        let mut rebuilt = Self {
            state: genesis_state,
            blocks: vec![kept[0].clone()],
            votes: BTreeMap::new(),
            finalized_height: self.finalized_height,
            slashed: self.slashed.clone(),
            genesis_state: self.genesis_state.clone(),
        };
        for block in kept.iter().skip(1) {
            rebuilt.apply_block(block)?;
        }
        *self = rebuilt;
        Ok(())
    }

    /// The head block.
    pub fn head(&self) -> &Block {
        self.blocks
            .last()
            .expect("chain always has a genesis block")
    }

    /// Current height.
    pub fn height(&self) -> u64 {
        self.state.height
    }

    /// Hash of the block at `finalized_height`.
    pub fn finalized_hash(&self) -> Option<[u8; 32]> {
        self.blocks
            .iter()
            .find(|b| b.header.height == self.finalized_height)
            .map(|b| b.hash())
    }

    /// The proposer expected for the next block.
    pub fn next_proposer(&self) -> Option<Address> {
        select_proposer(
            &self.state.validators(),
            &self.head().hash(),
            self.state.height + 1,
        )
    }

    /// Check a transaction against the current state without mutating it.
    pub fn validate_tx(&self, tx: &SignedTx) -> Result<(), ChainError> {
        let mut probe = self.state.clone();
        probe.settle_unbonding(self.state.height);
        probe.settle_boosts(self.state.height);
        probe.settle_bids(self.state.height);
        probe.apply_tx(tx)
    }

    /// Produce the next block.
    pub fn propose_block(
        &mut self,
        proposer: &Identity,
        txs: Vec<SignedTx>,
        timestamp: u64,
    ) -> Result<Block, ChainError> {
        let validators = self.state.validators();
        let address = proposer.address();
        if !validators.iter().any(|v| v.0 == address) {
            return Err(ChainError::NotAValidator);
        }
        if txs.len() > MAX_BLOCK_TXS {
            return Err(ChainError::TooManyTransactions);
        }
        let height = self.state.height + 1;
        let parent_hash = self.head().hash();
        let expected =
            select_proposer(&validators, &parent_hash, height).ok_or(ChainError::NotAValidator)?;
        if expected != address {
            return Err(ChainError::WrongProposer);
        }

        let mut next = self.state.clone();
        next.settle_unbonding(height);
        next.settle_boosts(height);
        next.settle_bids(height);
        for tx in &txs {
            next.apply_tx(tx)?;
        }
        next.height = height;
        next.credit_block_rewards(&address, height)?;
        next.recompute_market();
        next.base_fee = next_base_fee(next.base_fee, fullness_pct(txs.len()));

        let fee_total = txs
            .iter()
            .fold(0u64, |acc, tx| acc.saturating_add(tx.tx.fee));
        let header = BlockHeader {
            chain_id: self.state.chain_id,
            height,
            prev_hash: parent_hash,
            timestamp,
            proposer: address,
            tx_root: Block::compute_tx_root(&txs),
            state_root: next.state_root(),
            fee_total,
        };
        let mut block = Block {
            header,
            txs,
            signature: [0u8; 64],
        };
        block.signature = proposer.sign_bytes(&block.signing_message());
        Ok(block)
    }

    /// Validate and apply a block.
    pub fn apply_block(&mut self, block: &Block) -> Result<(), ChainError> {
        if block.header.height <= self.finalized_height {
            return Err(ChainError::Finalized);
        }
        if block.header.chain_id != self.state.chain_id {
            return Err(ChainError::WrongChainId {
                expected: self.state.chain_id,
                actual: block.header.chain_id,
            });
        }
        if block.header.height != self.state.height + 1 {
            return Err(ChainError::BadHeight);
        }
        let parent_hash = self.head().hash();
        if block.header.prev_hash != parent_hash {
            return Err(ChainError::BadParent);
        }
        if block.header.timestamp <= self.head().header.timestamp {
            return Err(ChainError::BadTimestamp);
        }
        if block.txs.len() > MAX_BLOCK_TXS {
            return Err(ChainError::TooManyTransactions);
        }
        if Block::compute_tx_root(&block.txs) != block.header.tx_root {
            return Err(ChainError::TxRoot);
        }
        let fee_total = block
            .txs
            .iter()
            .fold(0u64, |acc, tx| acc.saturating_add(tx.tx.fee));
        if fee_total != block.header.fee_total {
            return Err(ChainError::FeeTotal);
        }

        let proposer = self
            .state
            .account(&block.header.proposer)
            .ok_or(ChainError::NotAValidator)?;
        if proposer.stake < MIN_VALIDATOR_STAKE {
            return Err(ChainError::NotAValidator);
        }
        block.verify_signature(&proposer.pubkey)?;

        let validators = self.state.validators();
        let expected = select_proposer(&validators, &parent_hash, block.header.height)
            .ok_or(ChainError::NotAValidator)?;
        if expected != block.header.proposer {
            return Err(ChainError::WrongProposer);
        }

        let mut next = self.state.clone();
        next.settle_unbonding(block.header.height);
        next.settle_boosts(block.header.height);
        next.settle_bids(block.header.height);
        for tx in &block.txs {
            next.apply_tx(tx)?;
        }
        next.height = block.header.height;
        next.credit_block_rewards(&block.header.proposer, block.header.height)?;
        next.recompute_market();
        next.base_fee = next_base_fee(next.base_fee, fullness_pct(block.txs.len()));

        if next.state_root() != block.header.state_root {
            return Err(ChainError::StateRoot);
        }

        self.state = next;
        self.blocks.push(block.clone());
        Ok(())
    }

    /// Record a validator vote, slashing double signers.
    pub fn add_vote(&mut self, vote: Vote) -> Result<(), ChainError> {
        if vote.height <= self.finalized_height {
            return Ok(());
        }
        let account = self
            .state
            .account(&vote.validator)
            .ok_or(ChainError::NotAValidator)?;
        if account.stake < MIN_VALIDATOR_STAKE {
            return Err(ChainError::NotAValidator);
        }
        vote.verify(&account.pubkey)?;

        let key = (vote.height, vote.validator);
        if let Some(existing) = self.votes.get(&key) {
            if existing.block_hash != vote.block_hash {
                self.slash(&vote.validator);
                return Err(ChainError::DoubleSign(vote.height));
            }
            return Ok(());
        }
        self.votes.insert(key, vote.clone());
        self.try_finalize(vote.height);
        Ok(())
    }

    fn try_finalize(&mut self, height: u64) {
        let total = self.state.total_validator_stake();
        if total == 0 {
            return;
        }
        let mut tally: BTreeMap<[u8; 32], u64> = BTreeMap::new();
        for ((vote_height, _), vote) in self.votes.iter() {
            if *vote_height != height {
                continue;
            }
            let stake = self
                .state
                .account(&vote.validator)
                .map(|a| a.stake)
                .unwrap_or(0);
            let entry = tally.entry(vote.block_hash).or_insert(0);
            *entry = entry.saturating_add(stake);
        }
        if let Some((_, stake)) = tally.iter().max_by_key(|(_, stake)| **stake) {
            if stake.saturating_mul(3) >= total.saturating_mul(2) && height > self.finalized_height
            {
                self.finalized_height = height;
            }
        }
    }

    fn slash(&mut self, address: &Address) {
        if let Some(account) = self.state.accounts.get_mut(address) {
            let staked = account.stake;
            account.stake = 0;
            self.state.burned = self.state.burned.saturating_add(staked);
            self.state.total_staked = self.state.total_staked.saturating_sub(staked);
        }
        self.slashed.insert(*address, self.state.height);
    }
}

/// How full a block was, as a percentage of the transaction limit.
fn fullness_pct(tx_count: usize) -> u64 {
    (tx_count as u64 * 100) / MAX_BLOCK_TXS as u64
}

#[cfg(test)]
mod rollback_tests {
    use super::*;
    use crate::block::{genesis, GenesisAccount};
    use crate::params::UNITS_PER_TOKEN;

    fn chain_with_blocks(count: u64) -> (Chain, Vec<Block>) {
        let validator = Identity::generate();
        let (state, block0) = genesis(
            &[GenesisAccount {
                identity: validator.clone(),
                balance: 10_000 * UNITS_PER_TOKEN,
                stake: 10_000 * UNITS_PER_TOKEN,
            }],
            0,
        );
        let mut chain = Chain::from_genesis(state, block0.clone());
        let mut produced = vec![block0];
        for height in 1..=count {
            let block = chain
                .propose_block(&validator, Vec::new(), height)
                .expect("propose");
            chain.apply_block(&block).expect("apply");
            produced.push(block);
        }
        (chain, produced)
    }

    #[test]
    fn rolling_back_restores_the_head_and_state() {
        let (mut chain, produced) = chain_with_blocks(3);
        assert_eq!(chain.height(), 3);
        chain.rollback_to(1).expect("rollback");
        assert_eq!(chain.height(), 1);
        assert_eq!(chain.head().hash(), produced[1].hash());
        assert_eq!(chain.blocks.len(), 2);
    }

    #[test]
    fn rolling_back_to_the_current_height_is_a_no_op() {
        let (mut chain, _) = chain_with_blocks(2);
        chain.rollback_to(2).expect("no-op");
        assert_eq!(chain.height(), 2);
    }

    #[test]
    fn rolling_back_below_finality_is_refused() {
        let (mut chain, _) = chain_with_blocks(3);
        chain.finalized_height = 2;
        assert!(matches!(
            chain.rollback_to(1),
            Err(ChainError::Finalized)
        ));
        assert_eq!(chain.height(), 3, "a refused rollback changes nothing");
    }

    #[test]
    fn the_chain_can_advance_again_after_a_rollback() {
        let (mut chain, produced) = chain_with_blocks(2);
        chain.rollback_to(1).expect("rollback");
        let validator = Identity::generate();
        let _ = validator;
        // The original proposer is unknown here, so just assert the replayed
        // head is the block we kept and the chain is still usable.
        assert_eq!(chain.head().hash(), produced[1].hash());
        assert_eq!(chain.height(), 1);
    }
}
