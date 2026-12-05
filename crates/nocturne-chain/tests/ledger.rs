//! Ledger and consensus behaviour, exercised through the public API.

use nocturne_chain::params::{EPOCH_BLOCKS, RELAY_UNBONDING_BLOCKS, UNBONDING_BLOCKS};
use nocturne_chain::*;
use nocturne_crypto::{expected_amount, Identity, PaymentVoucher, VoucherAck, VOUCHER_VERSION};
use nocturne_tunnel::receipt::RECEIPT_VERSION;
use nocturne_tunnel::Receipt;

const UNIT: u64 = UNITS_PER_TOKEN;

struct Fixture {
    chain: Chain,
    validators: Vec<Identity>,
    user: Identity,
    relay: Identity,
}

fn fixture() -> Fixture {
    let v1 = Identity::generate();
    let v2 = Identity::generate();
    let v3 = Identity::generate();
    let user = Identity::generate();
    let relay = Identity::generate();
    let accounts = vec![
        GenesisAccount {
            identity: v1.clone(),
            balance: 1_000 * UNIT,
            stake: 50_000 * UNIT,
        },
        GenesisAccount {
            identity: v2.clone(),
            balance: 1_000 * UNIT,
            stake: 50_000 * UNIT,
        },
        GenesisAccount {
            identity: v3.clone(),
            balance: 1_000 * UNIT,
            stake: 50_000 * UNIT,
        },
        GenesisAccount {
            identity: user.clone(),
            balance: 10_000 * UNIT,
            stake: 0,
        },
        GenesisAccount {
            identity: relay.clone(),
            balance: 10_000 * UNIT,
            stake: 5_000 * UNIT,
        },
    ];
    let (state, block) = genesis(&accounts, 1_000_000);
    Fixture {
        chain: Chain::from_genesis(state, block),
        validators: vec![v1, v2, v3],
        user,
        relay,
    }
}

fn produce(chain: &mut Chain, validators: &[Identity], txs: Vec<SignedTx>) -> Block {
    let proposer_address = chain.next_proposer().expect("a validator is scheduled");
    let proposer = validators
        .iter()
        .find(|v| v.address() == proposer_address)
        .expect("scheduled proposer is known");
    let timestamp = chain.head().header.timestamp + 12;
    let block = chain
        .propose_block(proposer, txs, timestamp)
        .expect("block is valid");
    chain.apply_block(&block).expect("block applies");
    block
}

fn transfer(to: nocturne_crypto::Address, amount: u64, nonce: u64, fee: u64) -> Tx {
    Tx::new(nonce, fee, TxKind::Transfer { to, amount })
}

#[test]
fn transfer_moves_funds_and_pays_the_fee() {
    let mut f = fixture();
    let recipient = f.validators[0].address();
    let tx = SignedTx::sign(transfer(recipient, 100 * UNIT, 0, UNIT), &f.user);
    produce(&mut f.chain, &f.validators, vec![tx]);

    assert_eq!(
        f.chain.state.balance(&f.user.address()),
        (10_000 * UNIT - 100 * UNIT - UNIT) as u128
    );
    assert!(f.chain.state.balance(&recipient) >= (100 * UNIT) as u128);
    assert_eq!(f.chain.height(), 1);
}

#[test]
fn replayed_nonce_is_rejected() {
    let mut f = fixture();
    let tx = SignedTx::sign(transfer(f.validators[0].address(), UNIT, 0, UNIT), &f.user);
    produce(&mut f.chain, &f.validators, vec![tx.clone()]);
    let err = f.chain.validate_tx(&tx).unwrap_err();
    assert!(matches!(err, ChainError::Nonce { .. }));
}

#[test]
fn insufficient_funds_is_rejected() {
    let f = fixture();
    let tx = SignedTx::sign(
        transfer(f.validators[0].address(), 1_000_000 * UNIT, 0, 0),
        &f.user,
    );
    assert_eq!(
        f.chain.validate_tx(&tx).unwrap_err(),
        ChainError::InsufficientBalance
    );
}

#[test]
fn staking_and_unbonding_follow_the_timeline() {
    let mut f = fixture();
    let stake = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Stake {
                amount: 1_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![stake]);
    assert_eq!(
        f.chain.state.account(&f.user.address()).unwrap().stake,
        1_000 * UNIT
    );
    assert_eq!(
        f.chain.state.balance(&f.user.address()),
        (9_000 * UNIT) as u128
    );

    let unstake = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::Unstake {
                amount: 1_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![unstake]);
    let account = f.chain.state.account(&f.user.address()).unwrap().clone();
    assert_eq!(account.stake, 0);
    assert_eq!(account.unbonding, 1_000 * UNIT);

    for _ in 0..UNBONDING_BLOCKS {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let account = f.chain.state.account(&f.user.address()).unwrap();
    assert_eq!(account.unbonding, 0);
    assert_eq!(account.balance, (10_000 * UNIT) as u128);
}

#[test]
fn relay_unbonding_takes_fourteen_epochs() {
    let mut f = fixture();
    register_relay(&mut f);
    let unstake = SignedTx::sign(
        Tx::new(1, 0, TxKind::Unstake { amount: 100 * UNIT }),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![unstake]);
    let account = f.chain.state.account(&f.relay.address()).unwrap().clone();
    assert_eq!(account.unbonding, 100 * UNIT);
    assert_eq!(
        account.unbonding_until,
        f.chain.height() - 1 + RELAY_UNBONDING_BLOCKS
    );

    let unlock = account.unbonding_until;
    f.chain.state.settle_unbonding(unlock - 1);
    assert_eq!(
        f.chain.state.account(&f.relay.address()).unwrap().unbonding,
        100 * UNIT
    );
    f.chain.state.settle_unbonding(unlock);
    assert_eq!(
        f.chain.state.account(&f.relay.address()).unwrap().unbonding,
        0
    );
}

#[test]
fn relay_registration_requires_stake_and_a_sane_price() {
    let mut f = fixture();
    let register = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RegisterRelay {
                endpoint: "relay.nocturne.example:8443".into(),
                price_per_mb: 1_000,
                capacity_mbps: 500,
                identity_key: f.relay.public_key(),
                static_key: [5u8; 32],
                region: Region::Global,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![register]);
    let relay = f.chain.state.relays.get(&f.relay.address()).unwrap();
    assert_eq!(relay.price_per_mb, 1_000);

    let bad_price = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::RegisterRelay {
                endpoint: "relay.nocturne.example:8443".into(),
                price_per_mb: 0,
                capacity_mbps: 500,
                identity_key: f.relay.public_key(),
                static_key: [5u8; 32],
                region: Region::Global,
            },
        ),
        &f.relay,
    );
    assert_eq!(
        f.chain.validate_tx(&bad_price).unwrap_err(),
        ChainError::BadRelayPrice
    );

    let poor = Identity::generate();
    let mut probe = f.chain.state.clone();
    probe.accounts.insert(
        poor.address(),
        Account {
            pubkey: poor.public_key(),
            balance: (10 * UNIT) as u128,
            ..Default::default()
        },
    );
    let under_staked = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RegisterRelay {
                endpoint: "x:1".into(),
                price_per_mb: 1,
                capacity_mbps: 1,
                identity_key: poor.public_key(),
                static_key: [6u8; 32],
                region: Region::Global,
            },
        ),
        &poor,
    );
    assert_eq!(
        probe.apply_tx(&under_staked).unwrap_err(),
        ChainError::InsufficientRelayStake
    );
}

fn receipt_for(f: &Fixture, epoch: u64, price: u64, bytes: u64) -> Receipt {
    let mut receipt = Receipt {
        version: RECEIPT_VERSION,
        relay: f.relay.address(),
        client: f.user.address(),
        relay_pubkey: f.relay.public_key(),
        client_pubkey: f.user.public_key(),
        session_id: [3u8; 32],
        epoch,
        bytes_up: bytes,
        bytes_down: bytes,
        price_per_mb: price,
        issued_at: 1_000_100,
        relay_sig: [0u8; 64],
        client_sig: [0u8; 64],
    };
    receipt.sign_relay(&f.relay);
    receipt.sign_client(&f.user);
    receipt
}

fn register_relay(f: &mut Fixture) {
    let register = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RegisterRelay {
                endpoint: "relay.nocturne.example:8443".into(),
                price_per_mb: 1_000,
                capacity_mbps: 500,
                identity_key: f.relay.public_key(),
                static_key: [5u8; 32],
                region: Region::Global,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![register]);
}

#[test]
fn a_countersigned_receipt_raises_reputation_without_paying() {
    let mut f = fixture();
    register_relay(&mut f);
    for _ in 0..5 {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    assert!(f.chain.state.reward_pool > 0);

    let epoch = epoch_of(f.chain.height());
    let receipt = receipt_for(&f, epoch, 1_000, 1_048_576);
    let expected = receipt.amount();
    assert_eq!(expected, 2_000);

    let before = f.chain.state.balance(&f.relay.address());
    let claim = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::ClaimRelay {
                receipt: receipt.clone(),
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![claim]);
    assert_eq!(f.chain.state.balance(&f.relay.address()), before);
    let relay = f.chain.state.relays.get(&f.relay.address()).unwrap();
    assert_eq!(relay.earned, 0);
    assert_eq!(relay.reputation.score, ReputationScore::START + 10);
    assert!(relay.claimed_this_epoch > 0);

    let replay = SignedTx::sign(Tx::new(2, 0, TxKind::ClaimRelay { receipt }), &f.relay);
    assert_eq!(
        f.chain.validate_tx(&replay).unwrap_err(),
        ChainError::ReceiptReused
    );
}

#[test]
fn receipts_outside_the_epoch_window_are_rejected() {
    let mut f = fixture();
    register_relay(&mut f);
    for _ in 0..5 {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let future = epoch_of(f.chain.height()) + 5;
    let claim = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::ClaimRelay {
                receipt: receipt_for(&f, future, 1_000, 1_048_576),
            },
        ),
        &f.relay,
    );
    assert_eq!(
        f.chain.validate_tx(&claim).unwrap_err(),
        ChainError::ReceiptEpoch
    );
}

#[test]
fn a_relay_cannot_claim_a_different_price() {
    let mut f = fixture();
    register_relay(&mut f);
    for _ in 0..5 {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let epoch = epoch_of(f.chain.height());
    let claim = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::ClaimRelay {
                receipt: receipt_for(&f, epoch, 999, 1_048_576),
            },
        ),
        &f.relay,
    );
    assert_eq!(
        f.chain.validate_tx(&claim).unwrap_err(),
        ChainError::ReceiptPriceMismatch
    );
}

#[test]
fn only_the_scheduled_validator_can_propose() {
    let mut f = fixture();
    let scheduled = f.chain.next_proposer().unwrap();
    let other = f
        .validators
        .iter()
        .find(|v| v.address() != scheduled)
        .unwrap();
    let timestamp = f.chain.head().header.timestamp + 12;
    assert_eq!(
        f.chain.propose_block(other, vec![], timestamp).unwrap_err(),
        ChainError::WrongProposer
    );
}

#[test]
fn a_tampered_state_root_is_rejected() {
    let mut f = fixture();
    let proposer_address = f.chain.next_proposer().unwrap();
    let proposer = f
        .validators
        .iter()
        .find(|v| v.address() == proposer_address)
        .unwrap();
    let timestamp = f.chain.head().header.timestamp + 12;
    let mut block = f.chain.propose_block(proposer, vec![], timestamp).unwrap();
    block.header.state_root[0] ^= 1;
    block.signature = proposer.sign_bytes(&block.signing_message());
    assert_eq!(
        f.chain.apply_block(&block).unwrap_err(),
        ChainError::StateRoot
    );
}

#[test]
fn finality_needs_two_thirds_of_stake() {
    let mut f = fixture();
    let block = produce(&mut f.chain, &f.validators, vec![]);
    let hash = block.hash();

    f.chain
        .add_vote(Vote::new(1, hash, &f.validators[0]))
        .unwrap();
    assert_eq!(f.chain.finalized_height, 0, "one of three is not enough");

    // Exactly two thirds of stake is sufficient.
    f.chain
        .add_vote(Vote::new(1, hash, &f.validators[1]))
        .unwrap();
    assert_eq!(f.chain.finalized_height, 1);
    assert_eq!(f.chain.finalized_hash(), Some(hash));

    f.chain
        .add_vote(Vote::new(1, hash, &f.validators[2]))
        .unwrap();
    assert_eq!(f.chain.finalized_height, 1);
}

#[test]
fn finality_does_not_run_ahead_of_the_local_head() {
    let mut f = fixture();
    produce(&mut f.chain, &f.validators, vec![]);

    let proposer_address = f.chain.next_proposer().unwrap();
    let proposer = f
        .validators
        .iter()
        .find(|v| v.address() == proposer_address)
        .unwrap();
    let timestamp = f.chain.head().header.timestamp + 12;
    let block = f.chain.propose_block(proposer, vec![], timestamp).unwrap();
    let hash = block.hash();

    f.chain
        .add_vote(Vote::new(2, hash, &f.validators[0]))
        .unwrap();
    f.chain
        .add_vote(Vote::new(2, hash, &f.validators[1]))
        .unwrap();
    assert_eq!(
        f.chain.finalized_height, 0,
        "future votes must wait for the local block"
    );

    f.chain.apply_block(&block).unwrap();
    assert_eq!(f.chain.finalized_height, 2);
    assert_eq!(f.chain.finalized_hash(), Some(hash));
}

#[test]
fn finality_ignores_a_fork_the_node_does_not_have() {
    let mut f = fixture();
    let block = produce(&mut f.chain, &f.validators, vec![]);
    let mut fork = block.hash();
    fork[0] ^= 1;

    f.chain
        .add_vote(Vote::new(1, fork, &f.validators[0]))
        .unwrap();
    f.chain
        .add_vote(Vote::new(1, fork, &f.validators[1]))
        .unwrap();
    assert_eq!(f.chain.finalized_height, 0);
    assert_ne!(f.chain.finalized_hash(), Some(fork));
}

#[test]
fn a_node_catches_up_through_a_height_it_already_finalized() {
    let mut f = fixture();
    produce(&mut f.chain, &f.validators, vec![]);

    let proposer_address = f.chain.next_proposer().unwrap();
    let proposer = f
        .validators
        .iter()
        .find(|v| v.address() == proposer_address)
        .unwrap();
    let timestamp = f.chain.head().header.timestamp + 12;
    let block = f.chain.propose_block(proposer, vec![], timestamp).unwrap();

    f.chain.finalized_height = 2;
    f.chain
        .apply_block(&block)
        .expect("a missing block below the finalized height still applies");
    assert_eq!(f.chain.height(), 2);
}

#[test]
fn double_signing_is_slashed() {
    let mut f = fixture();
    let block = produce(&mut f.chain, &f.validators, vec![]);
    let hash = block.hash();
    let mut other = hash;
    other[0] ^= 1;

    f.chain
        .add_vote(Vote::new(1, hash, &f.validators[0]))
        .unwrap();
    let err = f
        .chain
        .add_vote(Vote::new(1, other, &f.validators[0]))
        .unwrap_err();
    assert_eq!(err, ChainError::DoubleSign(1));
    assert_eq!(
        f.chain
            .state
            .account(&f.validators[0].address())
            .unwrap()
            .stake,
        0
    );
    assert!(f.chain.slashed.contains_key(&f.validators[0].address()));
}

#[test]
fn state_is_deterministic_across_replicas() {
    let mut a = fixture();
    let mut b = Chain::from_genesis(a.chain.state.clone(), a.chain.head().clone());
    let tx = SignedTx::sign(
        transfer(a.validators[0].address(), 5 * UNIT, 0, UNIT),
        &a.user,
    );
    produce(&mut a.chain, &a.validators, vec![tx.clone()]);
    produce(&mut b, &a.validators, vec![tx]);
    assert_eq!(a.chain.state.state_root(), b.state.state_root());
    assert_eq!(a.chain.head().hash(), b.head().hash());
}

#[test]
fn emission_scales_with_measured_demand() {
    use nocturne_chain::params::{
        emission_pct, DEMAND_TARGET_BYTES, EMISSION_MAX_PCT, EMISSION_MIN_PCT,
    };

    assert_eq!(emission_pct(0), EMISSION_MIN_PCT);
    assert_eq!(emission_pct(DEMAND_TARGET_BYTES), EMISSION_MAX_PCT);
    assert_eq!(emission_pct(DEMAND_TARGET_BYTES * 10), EMISSION_MAX_PCT);

    let mid = emission_pct(DEMAND_TARGET_BYTES / 2);
    assert!(mid > EMISSION_MIN_PCT && mid < EMISSION_MAX_PCT);
}

#[test]
fn base_fee_tracks_block_fullness() {
    use nocturne_chain::params::next_base_fee;

    // Idle network: stays at zero, so a fee-free transaction is still valid.
    assert_eq!(next_base_fee(0, 0), 0);

    // Congestion starts charging, and repeated congestion compounds.
    let mut fee = 0;
    for _ in 0..10 {
        fee = next_base_fee(fee, 100);
    }
    assert!(fee >= 10);

    // Relief brings it back down.
    for _ in 0..200 {
        fee = next_base_fee(fee, 0);
    }
    assert_eq!(fee, 0);
}

#[test]
fn base_fee_is_burned_not_paid_out() {
    let mut f = fixture();
    f.chain.state.base_fee = 500;
    let supply_before = f.chain.state.total_supply;
    let before_burned = f.chain.state.burned;

    let tx = SignedTx::sign(transfer(f.relay.address(), 1_000, 0, 2_000), &f.user);
    f.chain.state.apply_tx(&tx).unwrap();

    assert_eq!(f.chain.state.burned, before_burned + 500);
    assert_eq!(f.chain.state.fee_pool, 1_500);
    assert_eq!(f.chain.state.total_supply, supply_before);
}

#[test]
fn an_epoch_of_traffic_raises_emission() {
    let mut f = fixture();
    let height = f.chain.state.height + 1;
    let idle = nocturne_chain::params::emission_at(height, f.chain.state.demand_bytes(height));

    f.chain.state.epoch_index = nocturne_chain::params::epoch_of(height);
    f.chain.state.epoch_bytes = nocturne_chain::params::DEMAND_TARGET_BYTES;
    let busy = nocturne_chain::params::emission_at(height, f.chain.state.demand_bytes(height));

    assert!(busy > idle, "demand should raise the reward, not lower it");
}

fn register(
    chain: &mut Chain,
    validators: &[Identity],
    relay: &Identity,
    price: u64,
    mbps: u32,
    nonce: u64,
) {
    register_in_region(chain, validators, relay, price, mbps, nonce, Region::Global);
}

fn register_in_region(
    chain: &mut Chain,
    validators: &[Identity],
    relay: &Identity,
    price: u64,
    mbps: u32,
    nonce: u64,
    region: Region,
) {
    let register = SignedTx::sign(
        Tx::new(
            nonce,
            0,
            TxKind::RegisterRelay {
                endpoint: "relay.nocturne.example:8443".into(),
                price_per_mb: price,
                capacity_mbps: mbps,
                identity_key: relay.public_key(),
                static_key: [7u8; 32],
                region,
            },
        ),
        relay,
    );
    produce(chain, validators, vec![register]);
}

#[test]
fn a_boost_raises_a_relays_weight_and_pays_the_booster() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);

    assert_eq!(f.chain.state.boost_multiplier_of(&f.relay.address()), 100);

    let boost = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Boost {
                relay: f.relay.address(),
                amount: 1_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![boost]);

    // One BOOST_UNIT should double the relay's weight, and the escrow is held.
    assert_eq!(f.chain.state.boosted(&f.relay.address()), 1_000 * UNIT);
    assert_eq!(f.chain.state.boost_multiplier_of(&f.relay.address()), 200);
    assert_eq!(
        f.chain.state.balance(&f.user.address()),
        (9_000 * UNIT) as u128
    );

    // Lock more than the cap allows and the weight stops at the ceiling.
    let huge = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::Boost {
                relay: f.relay.address(),
                amount: 9_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![huge]);
    assert_eq!(
        f.chain.state.boost_multiplier_of(&f.relay.address()),
        nocturne_chain::params::BOOST_MAX_PCT
    );
}

#[test]
fn a_boost_does_not_take_a_tier_one_receipt() {
    let mut f = fixture();
    register_relay(&mut f);
    for _ in 0..5 {
        produce(&mut f.chain, &f.validators, vec![]);
    }

    let boost = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Boost {
                relay: f.relay.address(),
                amount: 1_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![boost]);

    let booster_before = f.chain.state.balance(&f.user.address());
    let relay_before = f.chain.state.balance(&f.relay.address());
    let receipt = receipt_for(&f, epoch_of(f.chain.height()), 1_000, 1_048_576);
    let claim = SignedTx::sign(Tx::new(1, 0, TxKind::ClaimRelay { receipt }), &f.relay);
    produce(&mut f.chain, &f.validators, vec![claim]);

    // Tier-1 traffic is reputation-only; no balance moves for either party.
    assert_eq!(f.chain.state.balance(&f.user.address()), booster_before);
    assert_eq!(f.chain.state.balance(&f.relay.address()), relay_before);
    assert_eq!(
        f.chain
            .state
            .relays
            .get(&f.relay.address())
            .unwrap()
            .reputation
            .score,
        ReputationScore::START + 10
    );
}

#[test]
fn a_boost_escrow_returns_when_the_lock_expires() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let boost = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Boost {
                relay: f.relay.address(),
                amount: 500 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![boost]);
    let locked = f.chain.state.balance(&f.user.address());

    let until = f.chain.state.boosts.values().next().unwrap().expires_at;
    let mut later = f.chain.state.clone();
    later.settle_boosts(until - 1);
    assert_eq!(later.boosts.len(), 1, "the lock is still running");
    later.settle_boosts(until);
    assert!(later.boosts.is_empty());
    assert_eq!(
        later.balance(&f.user.address()),
        locked + (500 * UNIT) as u128
    );
}

#[test]
fn bids_discover_a_bandwidth_price() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    assert_eq!(
        f.chain.state.market.clearing_price_per_mb,
        nocturne_chain::params::MARKET_FLOOR_PRICE
    );

    let low = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Bid {
                relay: f.relay.address(),
                price_per_mb: 10,
                size_mb: 100,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![low]);
    assert_eq!(f.chain.state.market.clearing_price_per_mb, 10);

    // A better bid clears higher, and the escrow is held on chain.
    let bider = Identity::generate();
    let mut probe = f.chain.state.clone();
    probe.accounts.insert(
        bider.address(),
        Account {
            pubkey: bider.public_key(),
            balance: (1_000 * UNIT) as u128,
            ..Default::default()
        },
    );
    let high = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Bid {
                relay: f.relay.address(),
                price_per_mb: 50,
                size_mb: 10,
            },
        ),
        &bider,
    );
    probe.apply_tx(&high).unwrap();
    assert_eq!(probe.market.clearing_price_per_mb, 50);
    assert_eq!(probe.market.demand_mb, 110);
    assert_eq!(
        probe.balance(&bider.address()),
        (1_000 * UNIT - 500) as u128
    );

    // More capacity than demand drags the price back to the floor.
    let mut roomy = probe.clone();
    roomy
        .relays
        .get_mut(&f.relay.address())
        .unwrap()
        .capacity_mbps = 10_000_000;
    roomy.bids.clear();
    roomy.recompute_market();
    assert_eq!(
        roomy.market.clearing_price_per_mb,
        nocturne_chain::params::MARKET_FLOOR_PRICE
    );
    assert!(roomy.market.supply_mb > 1_000_000);
}

// ---- Escrow channels, regions, slashing, and the new economic invariants ----

fn open_channel(
    f: &mut Fixture,
    relay: &Identity,
    region: Region,
    deposit: u64,
    nonce: u64,
) -> [u8; 32] {
    let expiry = epoch_of(f.chain.height() + 1) + 1;
    let _ = expiry;
    let id = channel_id(f.user.address(), relay.address(), nonce, region, deposit);
    let tx = SignedTx::sign(
        Tx::new(
            nonce,
            0,
            TxKind::OpenChannel {
                relay: relay.address(),
                region,
                deposit,
                duration_epochs: 1,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![tx]);
    id
}

fn voucher_for(
    client: &Identity,
    relay: &Identity,
    channel_id: [u8; 32],
    seq: u64,
    bytes: u64,
    price: u64,
    epoch: u64,
) -> PaymentVoucher {
    let mut voucher = PaymentVoucher {
        version: VOUCHER_VERSION,
        channel_id,
        session_id: [9u8; 32],
        epoch,
        seq,
        bytes_up: bytes / 2,
        bytes_down: bytes - bytes / 2,
        amount: expected_amount(bytes, price),
        client: client.address(),
        relay: relay.address(),
        client_pubkey: client.public_key(),
        client_sig: [0u8; 64],
    };
    voucher.sign_client(client);
    voucher
}

#[test]
fn transfer_to_unseen_address_succeeds() {
    let mut f = fixture();
    let fresh = Identity::generate();
    let tx = SignedTx::sign(transfer(fresh.address(), 250 * UNIT, 0, 0), &f.user);
    produce(&mut f.chain, &f.validators, vec![tx]);
    assert_eq!(
        f.chain.state.balance(&fresh.address()),
        (250 * UNIT) as u128
    );
    assert!(f.chain.state.account(&fresh.address()).is_some());
}

#[test]
fn base_fee_is_enforced_and_burned() {
    let mut f = fixture();
    f.chain.state.base_fee = 100;
    let cheap = SignedTx::sign(transfer(f.validators[0].address(), UNIT, 0, 0), &f.user);
    assert_eq!(
        f.chain.validate_tx(&cheap).unwrap_err(),
        ChainError::FeeTooLow {
            required: 100,
            actual: 0
        }
    );

    let paid = SignedTx::sign(transfer(f.validators[0].address(), UNIT, 0, 100), &f.user);
    let burned_before = f.chain.state.burned;
    produce(&mut f.chain, &f.validators, vec![paid]);
    assert_eq!(f.chain.state.burned, burned_before + 100);
    assert_eq!(f.chain.state.fee_pool, 0);
}

#[test]
fn rebidding_refunds_the_old_escrow() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let before = f.chain.state.balance(&f.user.address());

    let first = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::Bid {
                relay: f.relay.address(),
                price_per_mb: 10,
                size_mb: 100,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![first]);
    assert_eq!(f.chain.state.balance(&f.user.address()), before - 1_000);

    let second = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::Bid {
                relay: f.relay.address(),
                price_per_mb: 20,
                size_mb: 100,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![second]);
    // The first 1_000 escrow is refunded; only the new 2_000 stays locked.
    assert_eq!(f.chain.state.balance(&f.user.address()), before - 2_000);
}

#[test]
fn invalid_transaction_leaves_the_sender_untouched() {
    let mut f = fixture();
    let before = f.chain.state.account(&f.user.address()).cloned().unwrap();
    let too_much = SignedTx::sign(
        transfer(Identity::generate().address(), 1_000_000 * UNIT, 0, 0),
        &f.user,
    );
    assert_eq!(
        f.chain.state.apply_tx(&too_much).unwrap_err(),
        ChainError::InsufficientBalance
    );
    let after = f.chain.state.account(&f.user.address()).cloned().unwrap();
    assert_eq!(before, after);
}

#[test]
fn self_dealing_loses_fifteen_percent() {
    let mut f = fixture();
    // Two keys controlled by the same attacker: a relay and a client.
    let attacker_relay = Identity::generate();
    let attacker_client = Identity::generate();
    let deposit = 100 * UNIT;

    // Fund the attacker's client and give the relay enough stake to register.
    f.chain.state.accounts.insert(
        attacker_client.address(),
        Account {
            pubkey: attacker_client.public_key(),
            balance: (1_000 * UNIT) as u128,
            ..Default::default()
        },
    );
    f.chain.state.accounts.insert(
        attacker_relay.address(),
        Account {
            pubkey: attacker_relay.public_key(),
            balance: (100 * UNIT) as u128,
            stake: PREMIUM_RELAY_STAKE,
            ..Default::default()
        },
    );
    f.chain.state.total_staked += PREMIUM_RELAY_STAKE as u128;

    let register = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RegisterRelay {
                endpoint: "attacker.example:9000".into(),
                price_per_mb: 1_000,
                capacity_mbps: 100,
                identity_key: attacker_relay.public_key(),
                static_key: [8u8; 32],
                region: Region::SG,
            },
        ),
        &attacker_relay,
    );
    produce(&mut f.chain, &f.validators, vec![register]);

    let expiry = epoch_of(f.chain.height() + 1) + 1;
    let _ = expiry;
    let id = channel_id(
        attacker_client.address(),
        attacker_relay.address(),
        0,
        Region::SG,
        deposit,
    );
    let open = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::OpenChannel {
                relay: attacker_relay.address(),
                region: Region::SG,
                deposit,
                duration_epochs: 1,
            },
        ),
        &attacker_client,
    );
    produce(&mut f.chain, &f.validators, vec![open]);

    let channel_remaining = |f: &Fixture, id: [u8; 32]| {
        f.chain
            .state
            .channels
            .get(&id)
            .map(|channel| channel.deposit.saturating_sub(channel.settled) as u128)
            .unwrap_or(0)
    };
    let net_before = f.chain.state.net_worth(&attacker_client.address())
        + f.chain.state.net_worth(&attacker_relay.address())
        + channel_remaining(&f, id);
    let burned_before = f.chain.state.burned;
    let pool_before = f.chain.state.reward_pool;

    let voucher = voucher_for(
        &attacker_client,
        &attacker_relay,
        id,
        1,
        4 * 1_048_576,
        1_000,
        epoch_of(f.chain.height() + 1),
    );
    let amount = voucher.amount as u64;
    let settle = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::SettleChannel {
                channel_id: id,
                voucher,
            },
        ),
        &attacker_relay,
    );
    produce(&mut f.chain, &f.validators, vec![settle]);

    let net_after = f.chain.state.net_worth(&attacker_client.address())
        + f.chain.state.net_worth(&attacker_relay.address())
        + channel_remaining(&f, id);
    assert_eq!(net_after, net_before - u128::from(amount) * 15 / 100);
    assert_eq!(
        f.chain.state.burned,
        burned_before + u128::from(amount) * 10 / 100
    );
    assert_eq!(
        f.chain.state.reward_pool,
        pool_before + u128::from(amount) * 5 / 100
    );
}

#[test]
fn premium_channel_settles_with_85_10_5_split() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let relay = f.relay.clone();
    let id = open_channel(&mut f, &relay, Region::Global, 100 * UNIT, 0);

    let relay_before = f.chain.state.balance(&f.relay.address());
    let burned_before = f.chain.state.burned;
    let pool_before = f.chain.state.reward_pool;

    let voucher = voucher_for(
        &f.user,
        &f.relay,
        id,
        1,
        4 * 1_048_576,
        1_000,
        epoch_of(f.chain.height() + 1),
    );
    let amount = voucher.amount as u64;
    let settle = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::SettleChannel {
                channel_id: id,
                voucher,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![settle]);

    assert_eq!(
        f.chain.state.balance(&f.relay.address()),
        relay_before + (amount * 85 / 100) as u128
    );
    assert_eq!(
        f.chain.state.burned,
        burned_before + u128::from(amount) * 10 / 100
    );
    assert_eq!(
        f.chain.state.reward_pool,
        pool_before + u128::from(amount) * 5 / 100
    );
    assert_eq!(f.chain.state.channels.get(&id).unwrap().settled, amount);
}

#[test]
fn boosters_share_paid_channel_revenue() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let relay = f.relay.clone();
    let id = open_channel(&mut f, &relay, Region::Global, 100 * UNIT, 0);

    let boost = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::Boost {
                relay: f.relay.address(),
                amount: 1_000 * UNIT,
            },
        ),
        &f.user,
    );
    produce(&mut f.chain, &f.validators, vec![boost]);
    let booster_before = f.chain.state.balance(&f.user.address());
    let relay_before = f.chain.state.balance(&f.relay.address());

    let voucher = voucher_for(
        &f.user,
        &f.relay,
        id,
        1,
        4 * 1_048_576,
        1_000,
        epoch_of(f.chain.height() + 1),
    );
    let amount = voucher.amount as u64;
    let settle = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::SettleChannel {
                channel_id: id,
                voucher,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![settle]);

    let relay_share = amount * 85 / 100;
    let booster_cut = relay_share * 40 / 100;
    assert_eq!(
        f.chain.state.balance(&f.user.address()),
        booster_before + booster_cut as u128
    );
    assert_eq!(
        f.chain.state.balance(&f.relay.address()),
        relay_before + (relay_share - booster_cut) as u128
    );
}

#[test]
fn sg_channel_to_global_relay_is_rejected() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let tx = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::OpenChannel {
                relay: f.relay.address(),
                region: Region::SG,
                deposit: 10 * UNIT,
                duration_epochs: 1,
            },
        ),
        &f.user,
    );
    assert_eq!(
        f.chain.validate_tx(&tx).unwrap_err(),
        ChainError::RegionMismatch
    );
}

#[test]
fn unstaked_relay_cannot_settle_or_claim() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let relay = f.relay.clone();
    let id = open_channel(&mut f, &relay, Region::Global, 100 * UNIT, 0);

    let unstake = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::Unstake {
                amount: 5_000 * UNIT,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![unstake]);

    let voucher = voucher_for(
        &f.user,
        &f.relay,
        id,
        1,
        1_048_576,
        1_000,
        epoch_of(f.chain.height() + 1),
    );
    let settle = SignedTx::sign(
        Tx::new(
            2,
            0,
            TxKind::SettleChannel {
                channel_id: id,
                voucher,
            },
        ),
        &f.relay,
    );
    assert_eq!(
        f.chain.validate_tx(&settle).unwrap_err(),
        ChainError::InsufficientRelayStake
    );
}

#[test]
fn slash_relay_burns_half_and_rewards_the_whistleblower() {
    let mut f = fixture();
    register(&mut f.chain, &f.validators, &f.relay, 1_000, 500, 0);
    let relay = f.relay.clone();
    let id = open_channel(&mut f, &relay, Region::Global, 100 * UNIT, 0);

    let ack = |voucher_id: [u8; 32]| {
        let mut ack = VoucherAck {
            channel_id: id,
            seq: 1,
            voucher_id,
            relay: f.relay.address(),
            relay_pubkey: f.relay.public_key(),
            relay_sig: [0u8; 64],
        };
        ack.sign_relay(&f.relay);
        ack
    };
    let proof = FraudProof {
        ack_a: ack([1u8; 32]),
        ack_b: ack([2u8; 32]),
    };

    let whistleblower = Identity::generate();
    f.chain.state.accounts.insert(
        whistleblower.address(),
        Account {
            pubkey: whistleblower.public_key(),
            balance: 0,
            ..Default::default()
        },
    );
    let stake_before = f.chain.state.account(&f.relay.address()).unwrap().stake;
    let burned_before = f.chain.state.burned;
    let slash = SignedTx::sign(Tx::new(0, 0, TxKind::SlashRelay { proof }), &whistleblower);
    produce(&mut f.chain, &f.validators, vec![slash]);

    let half = stake_before / 2;
    assert_eq!(
        f.chain.state.account(&f.relay.address()).unwrap().stake,
        stake_before - half
    );
    assert_eq!(f.chain.state.burned, burned_before + u128::from(half / 2));
    assert_eq!(
        f.chain.state.balance(&whistleblower.address()),
        (half - half / 2) as u128
    );
    assert!(!f.chain.state.relays.contains_key(&f.relay.address()));
    assert!(f.chain.state.slashed_relays.contains(&f.relay.address()));
}

#[test]
fn epoch_emission_scales_with_verified_burn() {
    let mut f = fixture();
    // Pretend the previous epoch burned 100 NOCT.
    f.chain.state.epoch_burn = 100 * UNIT;
    f.chain.state.last_epoch_minted = u64::MAX;
    let supply_before = f.chain.state.total_supply;
    let minted = f
        .chain
        .state
        .begin_block(EPOCH_BLOCKS)
        .expect("epoch mint succeeds");
    let expected = nocturne_chain::epoch_emission(1, 100 * UNIT);
    assert_eq!(minted, expected);
    assert_eq!(f.chain.state.total_supply, supply_before + expected);
    assert_eq!(f.chain.state.epoch_burn, 0);
}

#[test]
fn premium_sg_channel_settles_with_85_10_5_split() {
    let mut f = fixture();
    register_in_region(
        &mut f.chain,
        &f.validators,
        &f.relay,
        1_000,
        500,
        0,
        Region::SG,
    );
    let relay = f.relay.clone();
    let id = open_channel(&mut f, &relay, Region::SG, 100 * UNIT, 0);

    let relay_before = f.chain.state.balance(&f.relay.address());
    let burned_before = f.chain.state.burned;
    let pool_before = f.chain.state.reward_pool;
    let voucher = voucher_for(
        &f.user,
        &f.relay,
        id,
        1,
        4 * 1_048_576,
        1_000,
        epoch_of(f.chain.height() + 1),
    );
    let amount = voucher.amount as u64;
    let settle = SignedTx::sign(
        Tx::new(
            1,
            0,
            TxKind::SettleChannel {
                channel_id: id,
                voucher,
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![settle]);

    assert_eq!(
        f.chain.state.balance(&f.relay.address()),
        relay_before + (amount * 85 / 100) as u128
    );
    assert_eq!(
        f.chain.state.burned,
        burned_before + u128::from(amount) * 10 / 100
    );
    assert_eq!(
        f.chain.state.reward_pool,
        pool_before + u128::from(amount) * 5 / 100
    );
    assert_eq!(f.chain.state.channels.get(&id).unwrap().region, Region::SG);
}

#[test]
fn eu_channel_to_sg_relay_is_rejected() {
    let mut f = fixture();
    register_in_region(
        &mut f.chain,
        &f.validators,
        &f.relay,
        1_000,
        500,
        0,
        Region::SG,
    );
    let tx = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::OpenChannel {
                relay: f.relay.address(),
                region: Region::EU,
                deposit: 10 * UNIT,
                duration_epochs: 1,
            },
        ),
        &f.user,
    );
    assert_eq!(
        f.chain.validate_tx(&tx).unwrap_err(),
        ChainError::RegionMismatch
    );
}

#[test]
fn reputation_grows_with_successful_claims() {
    let mut f = fixture();
    register_relay(&mut f);
    let start = f
        .chain
        .state
        .relays
        .get(&f.relay.address())
        .unwrap()
        .reputation;
    assert_eq!(start.score, ReputationScore::START);
    assert_eq!(start.weight_pct(), 75);

    for _ in 0..5 {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let receipt = receipt_for(&f, epoch_of(f.chain.height()), 1_000, 1_048_576);
    let claim = SignedTx::sign(Tx::new(1, 0, TxKind::ClaimRelay { receipt }), &f.relay);
    produce(&mut f.chain, &f.validators, vec![claim]);

    let after = f
        .chain
        .state
        .relays
        .get(&f.relay.address())
        .unwrap()
        .reputation;
    assert_eq!(after.score, ReputationScore::START + 10);
    assert_eq!(after.samples, 1);
    assert!(after.weight_pct() > 50);
}

#[test]
fn healthy_probe_finalises_after_the_challenge_window() {
    let mut f = fixture();
    register_relay(&mut f);
    let epoch = epoch_of(f.chain.height());
    let probe = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RecordProbe {
                relay: f.relay.address(),
                region: Region::Global,
                rtt_ms: 20,
                epoch,
            },
        ),
        &f.validators[0],
    );
    produce(&mut f.chain, &f.validators, vec![probe]);
    assert_eq!(
        f.chain
            .state
            .relays
            .get(&f.relay.address())
            .unwrap()
            .uptime_sla_multiplier,
        100,
        "the old value remains until the probe finalises"
    );

    for _ in 0..nocturne_chain::params::GEO_PROBE_CHALLENGE_BLOCKS {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let relay = f.chain.state.relays.get(&f.relay.address()).unwrap();
    assert_eq!(relay.uptime_sla_multiplier, 100);
    assert_eq!(relay.last_probe_epoch, epoch);
    assert_eq!(relay.reputation.score, ReputationScore::START + 10);
}

#[test]
fn challenge_slashes_a_false_probe_reporter_and_zeroes_the_relay() {
    let mut f = fixture();
    register_relay(&mut f);
    let epoch = epoch_of(f.chain.height());
    let probe = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RecordProbe {
                relay: f.relay.address(),
                region: Region::Global,
                rtt_ms: 20,
                epoch,
            },
        ),
        &f.validators[0],
    );
    produce(&mut f.chain, &f.validators, vec![probe]);

    let reporter_stake = f
        .chain
        .state
        .account(&f.validators[0].address())
        .unwrap()
        .stake;
    let challenger_before = f.chain.state.balance(&f.validators[1].address());
    let challenge = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::ChallengeProbe {
                relay: f.relay.address(),
                epoch,
                observed_rtt_ms: 500,
            },
        ),
        &f.validators[1],
    );
    produce(&mut f.chain, &f.validators, vec![challenge]);

    let slash = reporter_stake * 5 / 100;
    assert_eq!(
        f.chain
            .state
            .account(&f.validators[0].address())
            .unwrap()
            .stake,
        reporter_stake - slash
    );
    assert_eq!(
        f.chain.state.balance(&f.validators[1].address()),
        challenger_before + (slash - slash / 2) as u128
    );
    let relay = f.chain.state.relays.get(&f.relay.address()).unwrap();
    assert_eq!(relay.uptime_sla_multiplier, 0);
    assert_eq!(relay.reputation.score, ReputationScore::START - 100);
    let probe = f
        .chain
        .state
        .probes
        .get(&(f.relay.address(), epoch))
        .unwrap();
    assert_eq!(probe.challenged_by, Some(f.validators[1].address()));
}

#[test]
fn probe_cannot_be_challenged_after_its_window() {
    let mut f = fixture();
    register_relay(&mut f);
    let epoch = epoch_of(f.chain.height());
    let probe = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::RecordProbe {
                relay: f.relay.address(),
                region: Region::Global,
                rtt_ms: 20,
                epoch,
            },
        ),
        &f.validators[0],
    );
    produce(&mut f.chain, &f.validators, vec![probe]);
    for _ in 0..=nocturne_chain::params::GEO_PROBE_CHALLENGE_BLOCKS {
        produce(&mut f.chain, &f.validators, vec![]);
    }
    let challenge = SignedTx::sign(
        Tx::new(
            0,
            0,
            TxKind::ChallengeProbe {
                relay: f.relay.address(),
                epoch,
                observed_rtt_ms: 500,
            },
        ),
        &f.validators[1],
    );
    assert_eq!(
        f.chain.validate_tx(&challenge).unwrap_err(),
        ChainError::ProbeWindowClosed
    );
}

#[test]
fn duplicate_probe_for_the_same_epoch_is_rejected() {
    let mut f = fixture();
    register_relay(&mut f);
    let epoch = epoch_of(f.chain.height());
    let probe = |nonce| {
        SignedTx::sign(
            Tx::new(
                nonce,
                0,
                TxKind::RecordProbe {
                    relay: f.relay.address(),
                    region: Region::Global,
                    rtt_ms: 20,
                    epoch,
                },
            ),
            &f.validators[0],
        )
    };
    produce(&mut f.chain, &f.validators, vec![probe(0)]);
    assert_eq!(
        f.chain.validate_tx(&probe(1)).unwrap_err(),
        ChainError::ProbeAlreadyRecorded
    );
}

#[test]
fn genesis_bootstraps_supply_stake_and_the_first_validator() {
    let validator = Identity::generate();
    let (state, block) = genesis(
        &[GenesisAccount {
            identity: validator.clone(),
            balance: 1_000 * UNIT,
            stake: 50_000 * UNIT,
        }],
        1_700_000_000,
    );
    assert_eq!(state.total_supply, u128::from(51_000 * UNIT));
    assert_eq!(state.total_staked, u128::from(50_000 * UNIT));
    assert_eq!(state.validators().len(), 1);
    let chain = Chain::from_genesis(state, block);
    assert_eq!(chain.next_proposer(), Some(validator.address()));
}

#[test]
fn epoch_emission_never_exceeds_the_u128_supply_cap() {
    let mut state = State::new(CHAIN_ID);
    state.total_supply = MAX_SUPPLY - 10;
    state.last_epoch_minted = u64::MAX;
    let minted = state.begin_block(0).unwrap();
    assert_eq!(minted, 10);
    assert_eq!(state.total_supply, MAX_SUPPLY);
    assert_eq!(state.mintable_headroom(), 0);
}
