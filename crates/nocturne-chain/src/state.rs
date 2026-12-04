//! Account state and the state transition function.
//!
//! Every mutation is deterministic: collections are ordered maps and sets, all
//! arithmetic is saturating or checked, and the resulting state hashes to the
//! same root on every node that applies the same transactions in the same
//! order.

use std::collections::{BTreeMap, BTreeSet};

use nocturne_crypto::hash::{hash_domain, hash_parts};
use nocturne_crypto::{Address, PaymentVoucher};
use serde::{Deserialize, Serialize};

use crate::error::ChainError;
use crate::params::{
    boost_multiplier_pct, epoch_emission, epoch_of, relay_epoch_capacity_bytes, Region,
    BID_VALID_BLOCKS, BOOSTER_SHARE_PCT, BOOST_LOCK_BLOCKS, GEO_PROBE_CHALLENGE_BLOCKS,
    GEO_PROBE_SLASH_PCT, MARKET_FLOOR_PRICE, MAX_CHANNEL_EPOCHS, MAX_CLAIM_PER_EPOCH,
    MAX_ENDPOINT_LEN, MAX_RELAY_PRICE, MAX_SUPPLY, MIN_RELAY_PRICE, MIN_VALIDATOR_STAKE,
    PREMIUM_BURN_PCT, PREMIUM_POOL_PCT, RELAY_SLASH_BURN_PCT, UNBONDING_BLOCKS,
};
use crate::tx::{FraudProof, SignedTx, TxKind};

/// Highest round-trip time a geo probe may report and still count as healthy.
pub const GEO_PROBE_MAX_RTT_MS: u32 = 250;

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

/// Tier-1 reputation for a relay.
///
/// The score starts at [`ReputationScore::START`] and moves with every
/// successful receipt, geo probe and challenge. It is a separate signal from
/// stake: a new relay can earn weight by serving traffic, and a relay that
/// fails probes loses weight without losing its stake.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReputationScore {
    /// Score in `0..=MAX`.
    pub score: u64,
    /// Number of observations folded into the score.
    pub samples: u64,
    /// Height of the last observation.
    pub last_updated: u64,
}

impl Default for ReputationScore {
    fn default() -> Self {
        Self {
            score: Self::START,
            samples: 0,
            last_updated: 0,
        }
    }
}

impl ReputationScore {
    /// Highest score.
    pub const MAX: u64 = 1_000;
    /// Starting score for a relay with no history.
    pub const START: u64 = 500;
    /// Weight multiplier in percent, from 50% at zero to 100% at [`Self::MAX`].
    pub fn weight_pct(self) -> u64 {
        50 + self.score.min(Self::MAX) / 20
    }

    /// Fold one healthy or unhealthy observation into the score.
    pub fn observe(&mut self, healthy: bool, height: u64) {
        self.samples = self.samples.saturating_add(1);
        self.last_updated = height;
        if healthy {
            self.score = self.score.saturating_add(10).min(Self::MAX);
        } else {
            self.score = self.score.saturating_sub(100);
        }
    }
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
    /// Community or premium region.
    pub region: Region,
    /// Epoch reward multiplier, 100 when healthy and 0 after a failed probe.
    pub uptime_sla_multiplier: u64,
    /// Epoch of the last accepted geo probe.
    pub last_probe_epoch: u64,
    /// Height of the most recent registration.
    pub registered_at: u64,
    /// Lifetime earnings.
    pub earned: u64,
    /// Epoch the claim counter belongs to.
    pub epoch: u64,
    /// Amount already claimed in `epoch`.
    pub claimed_this_epoch: u64,
    /// Tier-1 reputation.
    pub reputation: ReputationScore,
}

/// A validator geo probe waiting out its challenge window.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbeRecord {
    /// Relay being measured.
    pub relay: Address,
    /// Region the relay advertised.
    pub region: Region,
    /// Measured round-trip time.
    pub rtt_ms: u32,
    /// Validator that submitted the probe.
    pub reporter: Address,
    /// Epoch the probe belongs to.
    pub epoch: u64,
    /// Height the probe was recorded.
    pub recorded_at: u64,
    /// Last height at which it can be challenged.
    pub challenge_until: u64,
    /// Validator that successfully challenged it.
    pub challenged_by: Option<Address>,
    /// Whether the probe has been applied to the relay.
    pub finalized: bool,
}

/// A boost position: tokens locked behind one relay by one account.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct BoostKey {
    /// Relay the boost supports.
    pub relay: Address,
    /// Account that locked the tokens.
    pub owner: Address,
}

/// A live boost.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BoostPosition {
    /// Tokens locked.
    pub amount: u64,
    /// Height after which the escrow is returned.
    pub expires_at: u64,
}

/// A live bandwidth bid.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BidInfo {
    /// Relay the bid targets.
    pub relay: Address,
    /// Highest price per mebibyte the bidder will pay.
    pub price_per_mb: u64,
    /// Mebibytes the bidder wants.
    pub size_mb: u64,
    /// Height after which the escrow is returned.
    pub expires_at: u64,
}

impl BidInfo {
    /// Tokens held in escrow for this bid.
    pub fn escrow(&self) -> u64 {
        self.price_per_mb.saturating_mul(self.size_mb)
    }
}

/// A paid tunnel channel between one client and one relay.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct EscrowChannel {
    /// Channel identifier.
    pub id: [u8; 32],
    /// Client that funded the channel.
    pub client: Address,
    /// Relay that may settle it.
    pub relay: Address,
    /// Region requested by the client.
    pub region: Region,
    /// Tokens locked at open.
    pub deposit: u64,
    /// Tokens already settled.
    pub settled: u64,
    /// Highest voucher sequence seen.
    pub last_seq: u64,
    /// Cumulative bytes up at the last settlement.
    pub last_bytes_up: u64,
    /// Cumulative bytes down at the last settlement.
    pub last_bytes_down: u64,
    /// Epoch the channel was opened.
    pub opened_epoch: u64,
    /// Epoch after which the client may close and refund the remainder.
    pub expiry_epoch: u64,
    /// Whether the channel is closed.
    pub closed: bool,
}

/// What the auction cleared at.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Market {
    /// Uniform clearing price per mebibyte.
    pub clearing_price_per_mb: u64,
    /// Mebibytes bid at or above the clearing price.
    pub demand_mb: u64,
    /// Mebibytes the network advertises for the epoch.
    pub supply_mb: u64,
    /// Epoch the snapshot belongs to.
    pub epoch: u64,
    /// Bids that were live when the snapshot was taken.
    pub bids: u32,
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
    /// Total minted supply, gross of burns.
    pub total_supply: u128,
    /// Sum of all active stake.
    pub total_staked: u128,
    /// Tokens available to pay relay claims.
    pub reward_pool: u128,
    /// Fees collected in the block currently being applied.
    pub fee_pool: u128,
    /// Tokens destroyed by slashing and by burned base fees.
    pub burned: u128,
    /// Base fee every transaction in the next block must cover.
    pub base_fee: u64,
    /// Epoch the demand counter below refers to.
    pub epoch_index: u64,
    /// Bytes claimed by relays in that epoch. Drives legacy emission.
    pub epoch_bytes: u64,
    /// Verified premium burn in the current epoch. Drives the next emission.
    pub epoch_burn: u64,
    /// Verified premium bytes per relay in the current epoch.
    pub epoch_verified_bytes: BTreeMap<Address, u64>,
    /// Last epoch for which emission was minted.
    pub last_epoch_minted: u64,
    /// Paid escrow channels.
    pub channels: BTreeMap<[u8; 32], EscrowChannel>,
    /// Relays that have already been slashed.
    pub slashed_relays: BTreeSet<Address>,
    /// Tokens locked behind relays, keyed by (relay, owner).
    pub boosts: BTreeMap<BoostKey, BoostPosition>,
    /// Live bandwidth bids, one per bidder.
    pub bids: BTreeMap<Address, BidInfo>,
    /// Result of the most recent auction.
    pub market: Market,
    /// Geo probes keyed by `(relay, epoch)`.
    pub probes: BTreeMap<(Address, u64), ProbeRecord>,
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
            epoch_burn: 0,
            epoch_verified_bytes: BTreeMap::new(),
            last_epoch_minted: u64::MAX,
            channels: BTreeMap::new(),
            slashed_relays: BTreeSet::new(),
            boosts: BTreeMap::new(),
            bids: BTreeMap::new(),
            market: Market {
                clearing_price_per_mb: MARKET_FLOOR_PRICE,
                ..Default::default()
            },
            probes: BTreeMap::new(),
        }
    }

    /// Deterministic hash of the whole state.
    pub fn state_root(&self) -> [u8; 32] {
        let body = bincode::serialize(self).expect("state is serializable");
        hash_domain("nocturne/state", &body)
    }

    /// Gross tokens ever minted.
    pub fn total_minted(&self) -> u128 {
        self.total_supply
    }

    /// Tokens permanently destroyed.
    pub fn total_burned(&self) -> u128 {
        self.burned
    }

    /// Tokens still in circulation.
    pub fn circulating_supply(&self) -> u128 {
        self.total_supply.saturating_sub(self.burned)
    }

    /// Tokens that may still be minted before the hard cap.
    pub fn mintable_headroom(&self) -> u128 {
        MAX_SUPPLY.saturating_sub(self.circulating_supply())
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
    pub fn total_validator_stake(&self) -> u128 {
        self.accounts
            .values()
            .filter(|a| a.stake >= MIN_VALIDATOR_STAKE)
            .map(|a| a.stake as u128)
            .sum()
    }

    /// Bind an address to a public key, creating the account if needed.
    fn bind(&mut self, address: Address, pubkey: [u8; 32]) -> Result<(), ChainError> {
        match self.accounts.get_mut(&address) {
            Some(account) => {
                if account.pubkey != pubkey && account.pubkey != [0u8; 32] {
                    return Err(ChainError::KeyMismatch);
                }
                account.pubkey = pubkey;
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

    /// Credit `amount` to `address`, creating the account if needed.
    ///
    /// A transfer to a fresh address must work: that is how a new user receives
    /// their first tokens. The account starts with a zero public key and is
    /// bound the first time it sends a transaction.
    pub fn credit(&mut self, address: Address, amount: u64) -> Result<(), ChainError> {
        let account = self.accounts.entry(address).or_default();
        account.balance = account
            .balance
            .checked_add(amount)
            .ok_or(ChainError::Overflow)?;
        Ok(())
    }

    /// Tokens locked behind `relay` by every booster.
    pub fn boosted(&self, relay: &Address) -> u64 {
        self.boosts
            .iter()
            .filter(|(key, _)| &key.relay == relay)
            .map(|(_, position)| position.amount)
            .sum()
    }

    /// Selection weight for `relay`, in percent. 100 means "no boost".
    pub fn boost_multiplier_of(&self, relay: &Address) -> u64 {
        boost_multiplier_pct(self.boosted(relay))
    }

    /// Pay `amount` to the boosters of `relay`, pro rata to their lock.
    fn pay_boosters(&mut self, relay: &Address, amount: u64) {
        let total = self.boosted(relay);
        if total == 0 {
            return;
        }
        let mut paid = 0u64;
        let positions: Vec<(Address, u64)> = self
            .boosts
            .iter()
            .filter(|(key, _)| &key.relay == relay)
            .map(|(key, position)| (key.owner, position.amount))
            .collect();
        for (index, (owner, locked)) in positions.iter().enumerate() {
            let share = if index + 1 == positions.len() {
                amount - paid
            } else {
                (amount as u128 * *locked as u128 / total as u128) as u64
            };
            paid = paid.saturating_add(share);
            if let Some(account) = self.accounts.get_mut(owner) {
                account.balance = account.balance.saturating_add(share);
            }
        }
    }

    /// Return boost escrow whose lock has expired at `height`.
    pub fn settle_boosts(&mut self, height: u64) {
        let expired: Vec<(BoostKey, u64)> = self
            .boosts
            .iter()
            .filter(|(_, position)| position.expires_at <= height)
            .map(|(key, position)| (key.clone(), position.amount))
            .collect();
        for (key, amount) in expired {
            self.boosts.remove(&key);
            if let Some(account) = self.accounts.get_mut(&key.owner) {
                account.balance = account.balance.saturating_add(amount);
            }
        }
    }

    /// Return bid escrow whose reservation has expired at `height`.
    pub fn settle_bids(&mut self, height: u64) {
        let expired: Vec<(Address, BidInfo)> = self
            .bids
            .iter()
            .filter(|(_, bid)| bid.expires_at <= height)
            .map(|(bidder, bid)| (*bidder, bid.clone()))
            .collect();
        for (bidder, bid) in expired {
            self.bids.remove(&bidder);
            if let Some(account) = self.accounts.get_mut(&bidder) {
                account.balance = account.balance.saturating_add(bid.escrow());
            }
        }
        if !self.bids.is_empty() || height % crate::params::EPOCH_BLOCKS == 0 {
            self.recompute_market();
        }
    }

    /// Clear the live bids against advertised capacity.
    ///
    /// This is a uniform-price auction: every accepted bid pays the same price,
    /// the lowest one that still fits. Demand above supply pushes the price up,
    /// spare capacity pushes it back towards the floor, which is what makes the
    /// valuation move on its own.
    pub fn recompute_market(&mut self) {
        let supply_bytes: u64 = self
            .relays
            .values()
            .map(|relay| relay_epoch_capacity_bytes(relay.capacity_mbps))
            .fold(0u64, |acc, bytes| acc.saturating_add(bytes));
        let supply_mb = supply_bytes / (1024 * 1024);

        let mut bids: Vec<&BidInfo> = self.bids.values().collect();
        bids.sort_by_key(|bid| std::cmp::Reverse(bid.price_per_mb));

        let mut filled = 0u64;
        let mut clearing = MARKET_FLOOR_PRICE;
        let mut demand_mb = 0u64;
        for bid in &bids {
            if filled.saturating_add(bid.size_mb) > supply_mb && filled > 0 {
                break;
            }
            filled = filled.saturating_add(bid.size_mb);
            demand_mb = demand_mb.saturating_add(bid.size_mb);
            clearing = clearing.max(bid.price_per_mb);
        }

        self.market = Market {
            clearing_price_per_mb: clearing,
            demand_mb,
            supply_mb,
            epoch: epoch_of(self.height),
            bids: bids.len() as u32,
        };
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
    /// All checks run before any balance or nonce is touched, so an invalid
    /// transaction leaves the state exactly as it was.
    pub fn apply_tx(&mut self, signed: &SignedTx) -> Result<(), ChainError> {
        if signed.tx.chain_id != self.chain_id {
            return Err(ChainError::WrongChainId {
                expected: self.chain_id,
                actual: signed.tx.chain_id,
            });
        }
        let sender = signed.verify()?;
        let (nonce, balance, stake) = match self.accounts.get(&sender) {
            Some(account) => {
                if account.pubkey != [0u8; 32] && account.pubkey != signed.signer {
                    return Err(ChainError::KeyMismatch);
                }
                (account.nonce, account.balance, account.stake)
            }
            None => (0, 0, 0),
        };
        if nonce != signed.tx.nonce {
            return Err(ChainError::Nonce {
                expected: nonce,
                actual: signed.tx.nonce,
            });
        }
        if signed.tx.fee < self.base_fee {
            return Err(ChainError::FeeTooLow {
                required: self.base_fee,
                actual: signed.tx.fee,
            });
        }
        let required = signed
            .tx
            .fee
            .checked_add(signed.tx.transfer_value())
            .ok_or(ChainError::Overflow)?;
        if balance < required {
            return Err(ChainError::InsufficientBalance);
        }
        let height = self.height;
        let current_epoch = epoch_of(height);

        // Validate the action without mutating anything.
        match &signed.tx.kind {
            TxKind::Transfer { .. } | TxKind::Stake { .. } => {}
            TxKind::Unstake { amount } => {
                if stake < *amount {
                    return Err(ChainError::InsufficientStake);
                }
            }
            TxKind::RegisterRelay {
                endpoint,
                price_per_mb,
                identity_key,
                region,
                ..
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
                if stake < region.min_relay_stake() {
                    return Err(ChainError::InsufficientRelayStake);
                }
            }
            TxKind::ClaimRelay { receipt } => {
                self.validate_claim(sender, receipt, stake)?;
            }
            TxKind::Boost { relay, amount } => {
                if *amount == 0 {
                    return Err(ChainError::BadBoost);
                }
                if !self.relays.contains_key(relay) {
                    return Err(ChainError::UnknownRelay);
                }
            }
            TxKind::Bid {
                relay,
                price_per_mb,
                size_mb,
            } => {
                if !self.relays.contains_key(relay) {
                    return Err(ChainError::UnknownRelay);
                }
                if *size_mb == 0 {
                    return Err(ChainError::BadBid);
                }
                if !(MIN_RELAY_PRICE..=MAX_RELAY_PRICE).contains(price_per_mb) {
                    return Err(ChainError::BadRelayPrice);
                }
            }
            TxKind::OpenChannel {
                relay,
                region,
                deposit,
                duration_epochs,
            } => {
                if *deposit == 0 || *duration_epochs == 0 || *duration_epochs > MAX_CHANNEL_EPOCHS {
                    return Err(ChainError::BadChannel);
                }
                let relay_info = self.relays.get(relay).ok_or(ChainError::UnknownRelay)?;
                if *region != Region::Global && relay_info.region != *region {
                    return Err(ChainError::RegionMismatch);
                }
            }
            TxKind::SettleChannel {
                channel_id,
                voucher,
            } => {
                self.validate_settle(sender, channel_id, voucher, stake)?;
            }
            TxKind::CloseChannel { channel_id } => {
                self.validate_close(sender, channel_id)?;
            }
            TxKind::SlashRelay { proof } => {
                self.validate_slash(sender, proof)?;
            }
            TxKind::RecordProbe {
                relay,
                region,
                epoch,
                ..
            } => {
                if stake < MIN_VALIDATOR_STAKE {
                    return Err(ChainError::NotAValidator);
                }
                let relay_info = self.relays.get(relay).ok_or(ChainError::UnknownRelay)?;
                if relay_info.region != *region {
                    return Err(ChainError::RegionMismatch);
                }
                if *epoch != current_epoch {
                    return Err(ChainError::ReceiptEpoch);
                }
                if self.probes.contains_key(&(*relay, *epoch)) {
                    return Err(ChainError::ProbeAlreadyRecorded);
                }
            }
            TxKind::ChallengeProbe {
                relay,
                epoch,
                observed_rtt_ms,
            } => {
                if stake < MIN_VALIDATOR_STAKE {
                    return Err(ChainError::NotAValidator);
                }
                let probe = self
                    .probes
                    .get(&(*relay, *epoch))
                    .ok_or(ChainError::ProbeNotFound)?;
                if probe.finalized {
                    return Err(ChainError::ProbeWindowClosed);
                }
                if height > probe.challenge_until {
                    return Err(ChainError::ProbeWindowClosed);
                }
                if probe.reporter == sender {
                    return Err(ChainError::ProbeReporterConflict);
                }
                if *observed_rtt_ms <= GEO_PROBE_MAX_RTT_MS {
                    return Err(ChainError::BadProbeChallenge);
                }
            }
        }

        // Commit: bind the sender, debit fee and value, advance the nonce.
        self.bind(sender, signed.signer)?;
        {
            let account = self.accounts.get_mut(&sender).expect("bound above");
            account.balance -= required;
            account.nonce += 1;
        }
        self.burned = self.burned.saturating_add(self.base_fee as u128);
        self.fee_pool = self
            .fee_pool
            .saturating_add((signed.tx.fee - self.base_fee) as u128);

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
                    .checked_add(*amount as u128)
                    .ok_or(ChainError::Overflow)?;
            }
            TxKind::Unstake { amount } => {
                let unlock = height.saturating_add(UNBONDING_BLOCKS);
                let account = self.accounts.get_mut(&sender).expect("exists");
                account.stake -= amount;
                account.unbonding = account.unbonding.saturating_add(*amount);
                account.unbonding_until = account.unbonding_until.max(unlock);
                self.total_staked = self.total_staked.saturating_sub(*amount as u128);
            }
            TxKind::RegisterRelay {
                endpoint,
                price_per_mb,
                capacity_mbps,
                identity_key,
                static_key,
                region,
            } => {
                let entry = self.relays.entry(sender).or_insert_with(|| RelayInfo {
                    endpoint: endpoint.clone(),
                    price_per_mb: *price_per_mb,
                    capacity_mbps: *capacity_mbps,
                    identity_key: *identity_key,
                    static_key: *static_key,
                    region: *region,
                    uptime_sla_multiplier: 100,
                    last_probe_epoch: 0,
                    registered_at: height,
                    earned: 0,
                    epoch: current_epoch,
                    claimed_this_epoch: 0,
                    reputation: ReputationScore::default(),
                });
                entry.endpoint = endpoint.clone();
                entry.price_per_mb = *price_per_mb;
                entry.capacity_mbps = *capacity_mbps;
                entry.identity_key = *identity_key;
                entry.static_key = *static_key;
                entry.region = *region;
                entry.registered_at = height;
            }
            TxKind::ClaimRelay { receipt } => {
                let amount = receipt.amount();
                self.apply_claim(sender, receipt, amount);
            }
            TxKind::Boost { relay, amount } => {
                let key = BoostKey {
                    relay: *relay,
                    owner: sender,
                };
                let entry = self.boosts.entry(key).or_insert(BoostPosition {
                    amount: 0,
                    expires_at: 0,
                });
                entry.amount = entry
                    .amount
                    .checked_add(*amount)
                    .ok_or(ChainError::Overflow)?;
                entry.expires_at = height.saturating_add(BOOST_LOCK_BLOCKS);
            }
            TxKind::Bid {
                relay,
                price_per_mb,
                size_mb,
            } => {
                // Replacing a bid refunds the old escrow instead of silently
                // keeping it.
                if let Some(previous) = self.bids.remove(&sender) {
                    if let Some(account) = self.accounts.get_mut(&sender) {
                        account.balance = account.balance.saturating_add(previous.escrow());
                    }
                }
                self.bids.insert(
                    sender,
                    BidInfo {
                        relay: *relay,
                        price_per_mb: *price_per_mb,
                        size_mb: *size_mb,
                        expires_at: height.saturating_add(BID_VALID_BLOCKS),
                    },
                );
                self.recompute_market();
            }
            TxKind::OpenChannel {
                relay,
                region,
                deposit,
                duration_epochs,
            } => {
                let expiry_epoch = current_epoch.saturating_add(*duration_epochs);
                let id = channel_id(sender, *relay, signed.tx.nonce, *region, *deposit);
                self.channels.insert(
                    id,
                    EscrowChannel {
                        id,
                        client: sender,
                        relay: *relay,
                        region: *region,
                        deposit: *deposit,
                        settled: 0,
                        last_seq: 0,
                        last_bytes_up: 0,
                        last_bytes_down: 0,
                        opened_epoch: current_epoch,
                        expiry_epoch,
                        closed: false,
                    },
                );
            }
            TxKind::SettleChannel {
                channel_id,
                voucher,
            } => {
                self.apply_settle(sender, *channel_id, voucher);
            }
            TxKind::CloseChannel { channel_id } => {
                self.apply_close(sender, *channel_id);
            }
            TxKind::SlashRelay { proof } => {
                self.apply_slash(sender, proof);
            }
            TxKind::RecordProbe {
                relay,
                region,
                rtt_ms,
                epoch,
            } => {
                self.probes.insert(
                    (*relay, *epoch),
                    ProbeRecord {
                        relay: *relay,
                        region: *region,
                        rtt_ms: *rtt_ms,
                        reporter: sender,
                        epoch: *epoch,
                        recorded_at: height,
                        challenge_until: height.saturating_add(GEO_PROBE_CHALLENGE_BLOCKS),
                        challenged_by: None,
                        finalized: false,
                    },
                );
            }
            TxKind::ChallengeProbe {
                relay,
                epoch,
                observed_rtt_ms,
            } => {
                self.apply_probe_challenge(sender, *relay, *epoch, *observed_rtt_ms);
            }
        }
        Ok(())
    }

    fn validate_claim(
        &self,
        sender: Address,
        receipt: &nocturne_tunnel::Receipt,
        stake: u64,
    ) -> Result<(), ChainError> {
        receipt.validate().map_err(ChainError::BadReceipt)?;
        if receipt.relay != sender {
            return Err(ChainError::BadReceipt(
                "claim must be submitted by the relay".into(),
            ));
        }
        let relay = self.relays.get(&sender).ok_or(ChainError::UnknownRelay)?;
        if stake < relay.region.min_relay_stake() {
            return Err(ChainError::InsufficientRelayStake);
        }
        if receipt.price_per_mb != relay.price_per_mb {
            return Err(ChainError::ReceiptPriceMismatch);
        }
        let current_epoch = epoch_of(self.height);
        if receipt.epoch > current_epoch || receipt.epoch.saturating_add(1) < current_epoch {
            return Err(ChainError::ReceiptEpoch);
        }
        if self.used_receipts.contains(&receipt.id()) {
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
        if self.reward_pool < amount as u128 {
            return Err(ChainError::EmptyRewardPool);
        }
        Ok(())
    }

    fn apply_claim(&mut self, sender: Address, receipt: &nocturne_tunnel::Receipt, amount: u64) {
        let current_epoch = epoch_of(self.height);
        self.reward_pool -= amount as u128;
        self.used_receipts.insert(receipt.id());
        if self.epoch_index != current_epoch {
            self.epoch_index = current_epoch;
            self.epoch_bytes = 0;
        }
        self.epoch_bytes = self.epoch_bytes.saturating_add(receipt.total_bytes());

        let multiplier = self.boost_multiplier_of(&sender);
        let boosted =
            amount.saturating_mul(multiplier.saturating_sub(100)) / 100 * BOOSTER_SHARE_PCT / 100;
        // A boost can never take more than half of a relay's receipts, otherwise
        // locking capital would be a way to capture the network's payments.
        let booster_cut = boosted.min(amount / 2);
        let to_relay = amount - booster_cut;
        if booster_cut > 0 {
            self.pay_boosters(&sender, booster_cut);
        }

        let relay = self.relays.get_mut(&sender).expect("checked");
        let claimed = if relay.epoch == current_epoch {
            relay.claimed_this_epoch
        } else {
            0
        };
        relay.epoch = current_epoch;
        relay.claimed_this_epoch = claimed.saturating_add(amount);
        relay.earned = relay.earned.saturating_add(amount);
        relay.reputation.observe(true, self.height);
        let account = self
            .accounts
            .get_mut(&sender)
            .expect("relay has an account");
        account.balance = account.balance.saturating_add(to_relay);
    }

    fn validate_settle(
        &self,
        sender: Address,
        channel_id: &[u8; 32],
        voucher: &PaymentVoucher,
        stake: u64,
    ) -> Result<(), ChainError> {
        let channel = self
            .channels
            .get(channel_id)
            .ok_or(ChainError::UnknownChannel)?;
        if channel.closed {
            return Err(ChainError::ChannelClosed);
        }
        if channel.relay != sender {
            return Err(ChainError::NotChannelRelay);
        }
        if voucher.channel_id != *channel_id || voucher.client != channel.client {
            return Err(ChainError::BadVoucher(
                "voucher does not belong to this channel".into(),
            ));
        }
        if voucher.relay != sender {
            return Err(ChainError::BadVoucher(
                "voucher names a different relay".into(),
            ));
        }
        let relay = self.relays.get(&sender).ok_or(ChainError::UnknownRelay)?;
        if stake < relay.region.min_relay_stake() {
            return Err(ChainError::InsufficientRelayStake);
        }
        voucher
            .validate(relay.price_per_mb)
            .map_err(ChainError::BadVoucher)?;
        if voucher.seq <= channel.last_seq {
            return Err(ChainError::BadVoucher(
                "voucher sequence must increase".into(),
            ));
        }
        if voucher.amount < channel.settled as u128 || voucher.amount > channel.deposit as u128 {
            return Err(ChainError::BadVoucher(
                "voucher amount is outside the channel deposit".into(),
            ));
        }
        let current_epoch = epoch_of(self.height);
        if voucher.epoch > current_epoch || voucher.epoch.saturating_add(1) < current_epoch {
            return Err(ChainError::ReceiptEpoch);
        }
        if current_epoch > channel.expiry_epoch.saturating_add(1) {
            return Err(ChainError::ChannelExpired);
        }
        let delta = (voucher.amount - channel.settled as u128) as u64;
        let claimed = if relay.epoch == current_epoch {
            relay.claimed_this_epoch
        } else {
            0
        };
        if claimed.saturating_add(delta) > MAX_CLAIM_PER_EPOCH {
            return Err(ChainError::ClaimLimit);
        }
        Ok(())
    }

    fn apply_settle(&mut self, sender: Address, channel_id: [u8; 32], voucher: &PaymentVoucher) {
        let current_epoch = epoch_of(self.height);
        let (delta, bytes_delta) = {
            let channel = self.channels.get_mut(&channel_id).expect("checked");
            let delta = (voucher.amount - channel.settled as u128) as u64;
            let bytes_delta = voucher
                .bytes_up
                .saturating_sub(channel.last_bytes_up)
                .saturating_add(voucher.bytes_down.saturating_sub(channel.last_bytes_down));
            channel.settled = voucher.amount as u64;
            channel.last_seq = voucher.seq;
            channel.last_bytes_up = voucher.bytes_up;
            channel.last_bytes_down = voucher.bytes_down;
            (delta, bytes_delta)
        };

        let burn = delta * PREMIUM_BURN_PCT / 100;
        let pool = delta * PREMIUM_POOL_PCT / 100;
        let relay_share = delta.saturating_sub(burn).saturating_sub(pool);
        self.burned = self.burned.saturating_add(burn as u128);
        self.reward_pool = self.reward_pool.saturating_add(pool as u128);
        self.epoch_burn = self.epoch_burn.saturating_add(burn);
        self.epoch_verified_bytes
            .entry(sender)
            .and_modify(|bytes| *bytes = bytes.saturating_add(bytes_delta))
            .or_insert(bytes_delta);

        let relay = self.relays.get_mut(&sender).expect("checked");
        let claimed = if relay.epoch == current_epoch {
            relay.claimed_this_epoch
        } else {
            0
        };
        relay.epoch = current_epoch;
        relay.claimed_this_epoch = claimed.saturating_add(delta);
        relay.earned = relay.earned.saturating_add(relay_share);
        let account = self
            .accounts
            .get_mut(&sender)
            .expect("relay has an account");
        account.balance = account.balance.saturating_add(relay_share);
    }

    fn validate_close(&self, sender: Address, channel_id: &[u8; 32]) -> Result<(), ChainError> {
        let channel = self
            .channels
            .get(channel_id)
            .ok_or(ChainError::UnknownChannel)?;
        if channel.closed {
            return Err(ChainError::ChannelClosed);
        }
        if sender != channel.client && sender != channel.relay {
            return Err(ChainError::BadChannel);
        }
        let current_epoch = epoch_of(self.height);
        if sender == channel.client
            && current_epoch <= channel.expiry_epoch
            && channel.settled < channel.deposit
        {
            return Err(ChainError::ChannelNotExpired);
        }
        Ok(())
    }

    fn apply_close(&mut self, _sender: Address, channel_id: [u8; 32]) {
        let channel = self.channels.remove(&channel_id).expect("checked");
        let refund = channel.deposit.saturating_sub(channel.settled);
        if refund > 0 {
            let _ = self.credit(channel.client, refund);
        }
    }

    fn validate_slash(&self, _sender: Address, proof: &FraudProof) -> Result<(), ChainError> {
        proof
            .ack_a
            .verify_relay()
            .map_err(ChainError::BadFraudProof)?;
        proof
            .ack_b
            .verify_relay()
            .map_err(ChainError::BadFraudProof)?;
        if proof.ack_a.relay != proof.ack_b.relay {
            return Err(ChainError::BadFraudProof(
                "acknowledgements name different relays".into(),
            ));
        }
        if proof.ack_a.channel_id != proof.ack_b.channel_id || proof.ack_a.seq != proof.ack_b.seq {
            return Err(ChainError::BadFraudProof(
                "acknowledgements are for different channel or sequence".into(),
            ));
        }
        if proof.ack_a.voucher_id == proof.ack_b.voucher_id {
            return Err(ChainError::BadFraudProof(
                "acknowledgements are identical".into(),
            ));
        }
        let relay = proof.ack_a.relay;
        if self.slashed_relays.contains(&relay) {
            return Err(ChainError::RelaySlashed);
        }
        // The channel may already have been closed. The two signed
        // acknowledgements are the proof; if the channel is still present it
        // must belong to the accused relay, but a closed channel must not let
        // an equivocating relay escape the slash.
        if let Some(channel) = self.channels.get(&proof.ack_a.channel_id) {
            if channel.relay != relay {
                return Err(ChainError::BadFraudProof(
                    "channel belongs to a different relay".into(),
                ));
            }
        }
        let account = self.accounts.get(&relay).ok_or(ChainError::UnknownRelay)?;
        if account.stake == 0 {
            return Err(ChainError::InsufficientStake);
        }
        Ok(())
    }

    fn apply_slash(&mut self, sender: Address, proof: &FraudProof) {
        let relay = proof.ack_a.relay;
        let slash = {
            let account = self.accounts.get_mut(&relay).expect("checked");
            let slash = account.stake / 2;
            account.stake = account.stake.saturating_sub(slash);
            slash
        };
        self.total_staked = self.total_staked.saturating_sub(slash as u128);
        let burn = slash * RELAY_SLASH_BURN_PCT / 100;
        let reward = slash.saturating_sub(burn);
        self.burned = self.burned.saturating_add(burn as u128);
        let _ = self.credit(sender, reward);
        self.relays.remove(&relay);
        self.slashed_relays.insert(relay);
        for channel in self.channels.values_mut() {
            if channel.relay == relay {
                channel.closed = true;
            }
        }
    }

    /// Apply a challenge to a probe. The challenger must be a different
    /// validator and the observed latency must be unhealthy.
    fn apply_probe_challenge(
        &mut self,
        challenger: Address,
        relay: Address,
        epoch: u64,
        _observed_rtt_ms: u32,
    ) {
        let reporter = {
            let probe = self.probes.get_mut(&(relay, epoch)).expect("checked");
            probe.challenged_by = Some(challenger);
            probe.finalized = true;
            probe.reporter
        };
        if let Some(entry) = self.relays.get_mut(&relay) {
            entry.uptime_sla_multiplier = 0;
            entry.last_probe_epoch = epoch;
            entry.reputation.observe(false, self.height);
        }
        let slash = self
            .accounts
            .get(&reporter)
            .map(|account| account.stake * GEO_PROBE_SLASH_PCT / 100)
            .unwrap_or(0);
        if slash > 0 {
            if let Some(account) = self.accounts.get_mut(&reporter) {
                account.stake = account.stake.saturating_sub(slash);
            }
            self.total_staked = self.total_staked.saturating_sub(slash as u128);
            let burn = slash / 2;
            self.burned = self.burned.saturating_add(burn as u128);
            let _ = self.credit(challenger, slash.saturating_sub(burn));
        }
    }

    /// Apply probes whose challenge window has closed and drop stale records.
    fn finalize_probes(&mut self, height: u64) {
        let current_epoch = epoch_of(height);
        let due: Vec<(Address, u64)> = self
            .probes
            .iter()
            .filter(|(_, probe)| !probe.finalized && probe.challenge_until <= height)
            .map(|(key, _)| *key)
            .collect();
        for key in due {
            let healthy = {
                let probe = self.probes.get_mut(&key).expect("due");
                probe.finalized = true;
                probe.rtt_ms <= GEO_PROBE_MAX_RTT_MS && probe.challenged_by.is_none()
            };
            if let Some(relay) = self.relays.get_mut(&key.0) {
                relay.uptime_sla_multiplier = if healthy { 100 } else { 0 };
                relay.last_probe_epoch = key.1;
                relay.reputation.observe(healthy, height);
            }
        }
        self.probes
            .retain(|(_, epoch), probe| probe.finalized || *epoch + 1 >= current_epoch);
    }

    /// Mint the epoch emission and distribute it to the relays that carried
    /// verified paid traffic in the previous epoch.
    ///
    /// Called once at the start of a block, before transactions, so the
    /// previous epoch's counters are still intact.
    pub fn begin_block(&mut self, height: u64) -> Result<u128, ChainError> {
        self.finalize_probes(height);
        let current_epoch = epoch_of(height);
        if self.last_epoch_minted == current_epoch {
            return Ok(0);
        }
        let emission = epoch_emission(current_epoch, self.epoch_burn).min(self.mintable_headroom());
        if emission > 0 {
            self.total_supply = self.total_supply.saturating_add(emission);
            let weights: Vec<(Address, u128)> = self
                .relays
                .iter()
                .filter_map(|(address, relay)| {
                    let account = self.accounts.get(address)?;
                    if account.stake < relay.region.min_relay_stake()
                        || relay.uptime_sla_multiplier == 0
                    {
                        return None;
                    }
                    let bytes = self.epoch_verified_bytes.get(address).copied().unwrap_or(0);
                    if bytes == 0 {
                        return None;
                    }
                    Some((
                        *address,
                        bytes as u128 * relay.uptime_sla_multiplier as u128 / 100
                            * relay.reputation.weight_pct() as u128
                            / 100,
                    ))
                })
                .collect();
            let total_weight: u128 = weights.iter().map(|(_, weight)| *weight).sum();
            if total_weight == 0 {
                self.reward_pool = self.reward_pool.saturating_add(emission);
            } else {
                let mut paid: u128 = 0;
                for (index, (address, weight)) in weights.iter().enumerate() {
                    let share = if index + 1 == weights.len() {
                        emission - paid
                    } else {
                        emission
                            .checked_mul(*weight)
                            .and_then(|value| value.checked_div(total_weight))
                            .unwrap_or(0)
                    };
                    paid = paid.saturating_add(share);
                    if let Some(account) = self.accounts.get_mut(address) {
                        account.balance = account
                            .balance
                            .saturating_add(u64::try_from(share).unwrap_or(u64::MAX));
                    }
                }
            }
        }
        self.last_epoch_minted = current_epoch;
        self.epoch_burn = 0;
        self.epoch_verified_bytes.clear();
        self.epoch_index = current_epoch;
        self.epoch_bytes = 0;
        Ok(emission)
    }

    /// Pay the block's priority fees to the proposer.
    ///
    /// The base fee is burned in [`State::apply_tx`]; only the tip reaches the
    /// proposer. Epoch emission is handled by [`State::begin_block`].
    pub fn credit_block_rewards(
        &mut self,
        proposer: &Address,
        _height: u64,
    ) -> Result<u64, ChainError> {
        let fees = u64::try_from(self.fee_pool).unwrap_or(u64::MAX);
        self.fee_pool = 0;
        if fees > 0 {
            let account = self
                .accounts
                .get_mut(proposer)
                .ok_or(ChainError::NotAValidator)?;
            account.balance = account
                .balance
                .checked_add(fees)
                .ok_or(ChainError::Overflow)?;
        }
        Ok(0)
    }

    /// Total tokens held by `address` (balance + stake + unbonding).
    pub fn net_worth(&self, address: &Address) -> u128 {
        self.accounts
            .get(address)
            .map(|a| {
                (a.balance as u128)
                    .saturating_add(a.stake as u128)
                    .saturating_add(a.unbonding as u128)
            })
            .unwrap_or(0)
    }
}

/// Deterministic channel identifier. The client can compute the same value from
/// its own nonce, so it knows the channel id before it opens the tunnel.
pub fn channel_id(
    client: Address,
    relay: Address,
    nonce: u64,
    region: Region,
    deposit: u64,
) -> [u8; 32] {
    hash_parts(
        "nocturne/channel",
        &[
            client.as_bytes(),
            relay.as_bytes(),
            &nonce.to_le_bytes(),
            &[region.code()],
            &deposit.to_le_bytes(),
        ],
    )
}
