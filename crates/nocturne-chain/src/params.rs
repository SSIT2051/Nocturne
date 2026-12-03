//! Chain wide constants and the emission schedule.

/// Chain identifier, mixed into every transaction signature so a transaction
/// signed for one network cannot be replayed on another.
pub const CHAIN_ID: u32 = 0x4E4F_4354; // "NOCT"

/// Decimal places in one token.
pub const DECIMALS: u32 = 8;
/// Smallest unit in one whole token.
pub const UNITS_PER_TOKEN: u64 = 100_000_000;

/// Hard supply cap: 21,000,000 NOCT.
pub const MAX_SUPPLY: u64 = 21_000_000 * UNITS_PER_TOKEN;
/// Reward for the first block, halving every [`HALVING_INTERVAL`] blocks.
pub const INITIAL_BLOCK_REWARD: u64 = 50 * UNITS_PER_TOKEN;
/// Blocks between reward halvings.
pub const HALVING_INTERVAL: u64 = 210_000;

/// Share of each block reward routed to the relay reward pool, in percent.
pub const RELAY_REWARD_SHARE_PCT: u64 = 20;

/// Intended seconds between blocks on a public network.
pub const TARGET_BLOCK_TIME_SECS: u64 = 12;

/// Bytes a healthy epoch should carry, used to scale emission to demand.
/// 1 TiB per epoch (~1 GB per minute) is the target the schedule is tuned for.
pub const DEMAND_TARGET_BYTES: u64 = 1_099_511_627_776;

/// Emission floor, as a percentage of the halving schedule.
pub const EMISSION_MIN_PCT: u64 = 50;
/// Emission ceiling, as a percentage of the halving schedule.
pub const EMISSION_MAX_PCT: u64 = 300;
/// Block fullness above which the base fee rises.
pub const BASE_FEE_TRIGGER_PCT: u64 = 50;
/// Base fee growth per congested block, in eighths.
pub const BASE_FEE_STEP_EIGHTHS: u64 = 8;

/// Blocks per reward epoch (used to bound receipt claims).
pub const EPOCH_BLOCKS: u64 = 7_200;

/// Minimum stake for an account to propose and vote.
pub const MIN_VALIDATOR_STAKE: u64 = 10_000 * UNITS_PER_TOKEN;
/// Minimum stake for an account to operate a relay.
pub const MIN_RELAY_STAKE: u64 = 1_000 * UNITS_PER_TOKEN;
/// Blocks an unstake stays locked before funds return.
pub const UNBONDING_BLOCKS: u64 = 100;

/// Maximum number of transactions in a block.
pub const MAX_BLOCK_TXS: usize = 1_024;
/// Maximum bytes in a relay endpoint string.
pub const MAX_ENDPOINT_LEN: usize = 256;
/// Minimum price a relay may advertise, per mebibyte.
pub const MIN_RELAY_PRICE: u64 = 1;
/// Maximum price a relay may advertise, per mebibyte.
pub const MAX_RELAY_PRICE: u64 = 10_000_000;
/// Most a single relay may claim in one epoch.
pub const MAX_CLAIM_PER_EPOCH: u64 = 1_000 * UNITS_PER_TOKEN;

// ---- Boosting -------------------------------------------------------------

/// Blocks a boost stays locked before its escrow returns.
pub const BOOST_LOCK_BLOCKS: u64 = EPOCH_BLOCKS;
/// Boost, in tokens, that buys a 100% selection weight uplift on a relay.
pub const BOOST_UNIT: u64 = MIN_RELAY_STAKE;
/// Highest selection weight multiplier a relay can reach, in percent.
pub const BOOST_MAX_PCT: u64 = 400;
/// Share of the boosted uplift that goes to the boosters rather than the relay.
pub const BOOSTER_SHARE_PCT: u64 = 40;

/// Selection weight for a relay with `boosted` tokens locked behind it.
///
/// Boost is a demand signal: people lock NOCT on the relay whose capacity they
/// want more of. The uplift is linear but capped, so a whale cannot price every
/// other relay out of the pool.
pub fn boost_multiplier_pct(boosted: u64) -> u64 {
    let uplift = (boosted as u128 * 100 / BOOST_UNIT as u128) as u64;
    100 + uplift.min(BOOST_MAX_PCT - 100)
}

// ---- Bandwidth market -----------------------------------------------------

/// A bid stays live for one epoch.
pub const BID_VALID_BLOCKS: u64 = EPOCH_BLOCKS;
/// Price used when nobody is bidding.
pub const MARKET_FLOOR_PRICE: u64 = MIN_RELAY_PRICE;
/// Capacity a relay is assumed to sell per epoch, derived from `capacity_mbps`
/// and the target block time. One megabit-second is 125_000 bytes.
pub fn relay_epoch_capacity_bytes(capacity_mbps: u32) -> u64 {
    let seconds = EPOCH_BLOCKS.saturating_mul(TARGET_BLOCK_TIME_SECS);
    (capacity_mbps as u64)
        .saturating_mul(seconds)
        .saturating_mul(125_000)
        / 8
}

/// Emission multiplier for an epoch that carried `epoch_bytes`, as a percent.
///
/// Zero demand still pays half the schedule so a young network can attract
/// relays; full demand pays triple, which pulls capacity in when it is scarce.
pub fn emission_pct(epoch_bytes: u64) -> u64 {
    let used = epoch_bytes.min(DEMAND_TARGET_BYTES) as u128;
    let utilisation = used * 100 / DEMAND_TARGET_BYTES as u128;
    let span = (EMISSION_MAX_PCT - EMISSION_MIN_PCT) as u128;
    (EMISSION_MIN_PCT as u128 + span * utilisation / 100) as u64
}

/// Reward actually minted at `height` given measured demand.
pub fn emission_at(height: u64, epoch_bytes: u64) -> u64 {
    (block_reward(height) as u128 * emission_pct(epoch_bytes) as u128 / 100) as u64
}

/// Next base fee given the current one and how full the last block was.
pub fn next_base_fee(current: u64, fullness_pct: u64) -> u64 {
    let step = (current / BASE_FEE_STEP_EIGHTHS).max(1);
    if fullness_pct > BASE_FEE_TRIGGER_PCT {
        current.saturating_add(step)
    } else if current > 0 {
        current.saturating_sub(step)
    } else {
        0
    }
}

/// Block reward at `height`, before the supply cap is applied.
pub fn block_reward(height: u64) -> u64 {
    let halvings = height / HALVING_INTERVAL;
    if halvings >= 64 {
        return 0;
    }
    INITIAL_BLOCK_REWARD >> halvings
}

/// The epoch a block height belongs to.
pub fn epoch_of(height: u64) -> u64 {
    height / EPOCH_BLOCKS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reward_halves_on_schedule() {
        assert_eq!(block_reward(0), INITIAL_BLOCK_REWARD);
        assert_eq!(block_reward(HALVING_INTERVAL - 1), INITIAL_BLOCK_REWARD);
        assert_eq!(block_reward(HALVING_INTERVAL), INITIAL_BLOCK_REWARD / 2);
        assert_eq!(block_reward(HALVING_INTERVAL * 2), INITIAL_BLOCK_REWARD / 4);
        assert_eq!(block_reward(HALVING_INTERVAL * 100), 0);
    }

    #[test]
    fn emission_never_exceeds_the_cap() {
        let mut total: u128 = 0;
        for h in 0..(HALVING_INTERVAL * 64) {
            total += block_reward(h) as u128;
        }
        assert!(total <= MAX_SUPPLY as u128);
        // The schedule should come reasonably close to the cap.
        assert!(total > (MAX_SUPPLY as u128) * 99 / 100);
    }

    #[test]
    fn epoch_boundaries() {
        assert_eq!(epoch_of(0), 0);
        assert_eq!(epoch_of(EPOCH_BLOCKS - 1), 0);
        assert_eq!(epoch_of(EPOCH_BLOCKS), 1);
    }
}
