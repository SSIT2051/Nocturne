//! Account state and the state transition function.
//!
//! Every mutation is deterministic: collections are ordered maps and sets, all
//! arithmetic is saturating or checked, and the resulting state hashes to the
//! same root on every node that applies the same transactions in the same
//! order.

use std::collections::{BTreeMap, BTreeSet};

use nocturne_crypto::hash::hash_domain;
use nocturne_crypto::Address;
use serde::{Deserialize, Serialize};

use crate::error::ChainError;
use crate::params::{
    emission_at, epoch_of, MAX_CLAIM_PER_EPOCH, MAX_ENDPOINT_LEN, MAX_RELAY_PRICE, MAX_SUPPLY,
    MIN_RELAY_PRICE, MIN_RELAY_STAKE, MIN_VALIDATOR_STAKE, RELAY_REWARD_SHARE_PCT,
    UNBONDING_BLOCKS,
};
use crate::tx::{SignedTx, TxKind};

/// Per account ledger entry.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    /// Ed25519 public key, bound to the address on first use.
    pub pubkey: [u8; 32],
    /// Spendable balance.
    pub balance: u64,
    /// Next expected transaction nonce.
    pub nonce: u64,
    /// Active validator stake.
    pub stake: u64,
    /// Stake that is unbonding.
    pub unbonding: u64,
    /// Height at which unbonding completes.
    pub unbonding_until: u64,
}

/// Relay registry entry.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RelayInfo {
    /// Advertised endpoint, `host:port`.
    pub endpoint: String,
    /// Advertised price per mebibyte.
    pub price_per_mb: u64,
    /// Advertised capacity in megabits per second.
    pub capacity_mbps: u32,
    /// Ed25519 public key clients pin.
    pub identity_key: [u8; 32],
    /// X25519 static public key clients pin.
    pub static_key: [u8; 32],
    /// Height of the most recent registration.
    pub registered_at: u64,
    /// Lifetime earnings.
    pub earned: u64,
    /// Epoch the claim counter belongs to.
    pub epoch: u64,
    /// Amount already claimed in `epoch`.
    pub claimed_this_epoch: u64,
}

/// The full ledger state.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    /// Chain identifier.
    pub chain_id: u32,
    /// Height of the last applied block.
    pub height: u64,
    /// All accounts.
    pub accounts: BTreeMap<Address, Account>,
    /// All registered relays.
    pub relays: BTreeMap<Address, RelayInfo>,
    /// Receipt identifiers that have already been paid.
    pub used_receipts: BTreeSet<[u8; 32]>,
    /// Total minted supply.
    pub total_supply: u64,
    /// Sum of all active stake.
    pub total_staked: u64,
    /// Tokens available to pay relay claims.
    pub reward_pool: u64,
    /// Fees collected in the block currently being applied.
    pub fee_pool: u64,
    /// Tokens destroyed by slashing and by burned base fees.
    pub burned: u64,
    /// Base fee every transaction in the next block must cover.
    pub base_fee: u64,
    /// Epoch the demand counter below refers to.
    pub epoch_index: u64,
    /// Bytes claimed by relays in that epoch. Drives emission.
    pub epoch_bytes: u64,
}

impl State {
    /// An empty state for `chain_id`.
    pub fn new(chain_id: u32) -> Self {
        Self {
            chain_id,
            height: 0,
            accounts: BTreeMap::new(),
            relays: BTreeMap::new(),
            used_receipts: BTreeSet::new(),
            total_supply: 0,
            total_staked: 0,
            reward_pool: 0,
            fee_pool: 0,
            burned: 0,
            base_fee: 0,
            epoch_index: 0,
            epoch_bytes: 0,
        }
    }

    /// Deterministic hash of the whole state.
    pub fn state_root(&self) -> [u8; 32] {
        let body = bincode::serialize(self).expect("state is serializable");
        hash_domain("nocturne/state", &body)
    }

    /// Claimed bytes that count towards the demand signal at `height`.
    ///
    /// Demand is measured, not guessed: only countersigned receipts move the
    /// number, and it resets when the epoch rolls over.
    pub fn demand_bytes(&self, height: u64) -> u64 {
        if self.epoch_index == epoch_of(height) {
            self.epoch_bytes
        } else {
            0
        }
    }

    /// Look up an account.
    pub fn account(&self, address: &Address) -> Option<&Account> {
        self.accounts.get(address)
    }

    /// Spendable balance, or zero for an unknown account.
    pub fn balance(&self, address: &Address) -> u64 {
        self.accounts.get(address).map(|a| a.balance).unwrap_or(0)
    }

    /// All active validators as `(address, pubkey, stake)`, in address order.
    pub fn validators(&self) -> Vec<(Address, [u8; 32], u64)> {
        self.accounts
            .iter()
            .filter(|(_, a)| a.stake >= MIN_VALIDATOR_STAKE)
            .map(|(address, a)| (*address, a.pubkey, a.stake))
            .collect()
    }

    /// Total stake held by active validators.
    pub fn total_validator_stake(&self) -> u64 {
        self.accounts
            .values()
            .filter(|a| a.stake >= MIN_VALIDATOR_STAKE)
            .map(|a| a.stake)
            .sum()
    }

    /// Bind an address to a public key, creating the account if needed.
    fn bind(&mut self, address: Address, pubkey: [u8; 32]) -> Result<(), ChainError> {
        match self.accounts.get_mut(&address) {
            Some(account) => {
                if account.pubkey != pubkey {
                    return Err(ChainError::KeyMismatch);
                }
                Ok(())
            }
            None => {
                self.accounts.insert(
                    address,
                    Account {
                        pubkey,
                        ..Default::default()
                    },
                );
                Ok(())
            }
        }
    }

    /// Credit `amount` to `address`.
    pub fn credit(&mut self, address: Address, amount: u64) -> Result<(), ChainError> {
        let account = self
            .accounts
            .get_mut(&address)
            .ok_or(ChainError::InsufficientBalance)?;
        account.balance = account
            .balance
            .checked_add(amount)
            .ok_or(ChainError::Overflow)?;
        Ok(())
    }

    /// Release unbonding stake whose lock has expired at `height`.
    pub fn settle_unbonding(&mut self, height: u64) {
        for account in self.accounts.values_mut() {
            if account.unbonding > 0 && account.unbonding_until <= height {
                account.balance = account.balance.saturating_add(account.unbonding);
                account.unbonding = 0;
                account.unbonding_until = 0;
            }
        }
    }

    /// Apply one signed transaction.
    ///
    /// The transaction is applied atomically: on error nothing is mutated.
    /// Callers that need this guarantee should work on a clone, which is what
    /// block validation does.
    pub fn apply_tx(&mut self, signed: &SignedTx) -> Result<(), ChainError> {
        if signed.tx.chain_id != self.chain_id {
            return Err(ChainError::WrongChainId {
                expected: self.chain_id,
                actual: signed.tx.chain_id,
            });
        }
        let sender = signed.verify()?;
        self.bind(sender, signed.signer)?;

        let account = self.accounts.get(&sender).expect("just bound");
        if account.nonce != signed.tx.nonce {
            return Err(ChainError::Nonce {
                expected: account.nonce,
                actual: signed.tx.nonce,
            });
        }
        let required = signed
            .tx
            .fee
            .checked_add(signed.tx.transfer_value())
            .ok_or(ChainError::Overflow)?;
        if account.balance < required {
            return Err(ChainError::InsufficientBalance);
        }
        let stake = account.stake;
        let height = self.height;

        // Debit the fee and value up front, then apply the action.
        {
            let account = self.accounts.get_mut(&sender).expect("exists");
            account.balance -= required;
            account.nonce += 1;
        }
        let burned_share = self.base_fee.min(signed.tx.fee);
        self.burned = self.burned.saturating_add(burned_share);
        self.fee_pool = self.fee_pool.saturating_add(signed.tx.fee - burned_share);

        match &signed.tx.kind {
            TxKind::Transfer { to, amount } => {
                self.credit(*to, *amount)?;
            }
            TxKind::Stake { amount } => {
                let account = self.accounts.get_mut(&sender).expect("exists");
                account.stake = account
                    .stake
                    .checked_add(*amount)
                    .ok_or(ChainError::Overflow)?;
                self.total_staked = self
                    .total_staked
                    .checked_add(*amount)
                    .ok_or(ChainError::Overflow)?;
            }
            TxKind::Unstake { amount } => {
                if stake < *amount {
                    return Err(ChainError::InsufficientStake);
                }
                let unlock = height.saturating_add(UNBONDING_BLOCKS);
                let account = self.accounts.get_mut(&sender).expect("exists");
                account.stake -= amount;
                account.unbonding = account.unbonding.saturating_add(*amount);
                account.unbonding_until = account.unbonding_until.max(unlock);
                self.total_staked = self.total_staked.saturating_sub(*amount);
            }
            TxKind::RegisterRelay {
                endpoint,
                price_per_mb,
                capacity_mbps,
                identity_key,
                static_key,
            } => {
                if endpoint.is_empty() || endpoint.len() > MAX_ENDPOINT_LEN {
                    return Err(ChainError::BadEndpoint);
                }
                if !(MIN_RELAY_PRICE..=MAX_RELAY_PRICE).contains(price_per_mb) {
                    return Err(ChainError::BadRelayPrice);
                }
                if Address::from_public_key(identity_key) != sender {
                    return Err(ChainError::KeyMismatch);
                }
                let account = self.accounts.get(&sender).expect("exists");
                if account.stake < MIN_RELAY_STAKE {
                    return Err(ChainError::InsufficientRelayStake);
                }
                let entry = self.relays.entry(sender).or_insert_with(|| RelayInfo {
                    endpoint: endpoint.clone(),
                    price_per_mb: *price_per_mb,
                    capacity_mbps: *capacity_mbps,
                    identity_key: *identity_key,
                    static_key: *static_key,
                    registered_at: height,
                    earned: 0,
                    epoch: epoch_of(height),
                    claimed_this_epoch: 0,
                });
                entry.endpoint = endpoint.clone();
                entry.price_per_mb = *price_per_mb;
                entry.capacity_mbps = *capacity_mbps;
                entry.identity_key = *identity_key;
                entry.static_key = *static_key;
                entry.registered_at = height;
            }
            TxKind::ClaimRelay { receipt } => {
                self.claim_receipt(sender, receipt)?;
            }
        }
        Ok(())
    }

    fn claim_receipt(
        &mut self,
        sender: Address,
        receipt: &nocturne_tunnel::Receipt,
    ) -> Result<(), ChainError> {
        receipt.validate().map_err(ChainError::BadReceipt)?;
        if receipt.relay != sender {
            return Err(ChainError::BadReceipt(
                "claim must be submitted by the relay".into(),
            ));
        }
        let relay = self.relays.get(&sender).ok_or(ChainError::UnknownRelay)?;
        if receipt.price_per_mb != relay.price_per_mb {
            return Err(ChainError::ReceiptPriceMismatch);
        }
        let current_epoch = epoch_of(self.height);
        if receipt.epoch > current_epoch || receipt.epoch + 1 < current_epoch {
            return Err(ChainError::ReceiptEpoch);
        }
        let id = receipt.id();
        if self.used_receipts.contains(&id) {
            return Err(ChainError::ReceiptReused);
        }
        let amount = receipt.amount();
        let claimed = if relay.epoch == current_epoch {
            relay.claimed_this_epoch
        } else {
            0
        };
        if claimed.saturating_add(amount) > MAX_CLAIM_PER_EPOCH {
            return Err(ChainError::ClaimLimit);
        }
        if self.reward_pool < amount {
            return Err(ChainError::EmptyRewardPool);
        }

        self.reward_pool -= amount;
        self.used_receipts.insert(id);
        if self.epoch_index != current_epoch {
            self.epoch_index = current_epoch;
            self.epoch_bytes = 0;
        }
        self.epoch_bytes = self.epoch_bytes.saturating_add(receipt.total_bytes());
        let relay = self.relays.get_mut(&sender).expect("checked");
        relay.epoch = current_epoch;
        relay.claimed_this_epoch = claimed.saturating_add(amount);
        relay.earned = relay.earned.saturating_add(amount);
        let account = self
            .accounts
            .get_mut(&sender)
            .expect("relay has an account");
        account.balance = account.balance.saturating_add(amount);
        Ok(())
    }

    /// Mint the block reward and pay the proposer.
    ///
    /// Returns the reward actually minted (zero once the supply cap is hit).
    pub fn credit_block_rewards(
        &mut self,
        proposer: &Address,
        height: u64,
    ) -> Result<u64, ChainError> {
        let remaining = MAX_SUPPLY.saturating_sub(self.total_supply);
        let reward = emission_at(height, self.demand_bytes(height)).min(remaining);
        let relay_share = reward * RELAY_REWARD_SHARE_PCT / 100;
        let proposer_share = reward - relay_share;
        let fees = self.fee_pool;
        self.fee_pool = 0;
        self.total_supply = self.total_supply.saturating_add(reward);
        self.reward_pool = self.reward_pool.saturating_add(relay_share);

        let account = self
            .accounts
            .get_mut(proposer)
            .ok_or(ChainError::NotAValidator)?;
        account.balance = account
            .balance
            .checked_add(proposer_share)
            .and_then(|b| b.checked_add(fees))
            .ok_or(ChainError::Overflow)?;
        Ok(reward)
    }

    /// Total tokens held by `address` (balance + stake + unbonding).
    pub fn net_worth(&self, address: &Address) -> u64 {
        self.accounts
            .get(address)
            .map(|a| {
                a.balance
                    .saturating_add(a.stake)
                    .saturating_add(a.unbonding)
            })
            .unwrap_or(0)
    }
}
