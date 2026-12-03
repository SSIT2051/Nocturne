//! Ledger and consensus behaviour, exercised through the public API.

use nocturne_chain::params::UNBONDING_BLOCKS;
use nocturne_chain::*;
use nocturne_crypto::Identity;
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
        10_000 * UNIT - 100 * UNIT - UNIT
    );
    assert!(f.chain.state.balance(&recipient) >= 100 * UNIT);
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
    assert_eq!(f.chain.state.balance(&f.user.address()), 9_000 * UNIT);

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
    assert_eq!(account.balance, 10_000 * UNIT);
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
            balance: 10 * UNIT,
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
        session_id: [3u8; 16],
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
            },
        ),
        &f.relay,
    );
    produce(&mut f.chain, &f.validators, vec![register]);
}

#[test]
fn a_countersigned_receipt_pays_the_relay_exactly_once() {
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
    assert_eq!(f.chain.state.balance(&f.relay.address()), before + expected);
    assert_eq!(
        f.chain.state.relays.get(&f.relay.address()).unwrap().earned,
        expected
    );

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
