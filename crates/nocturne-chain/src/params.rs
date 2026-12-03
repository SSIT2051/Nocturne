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
