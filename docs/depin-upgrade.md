# Nocturne DePIN protocol upgrade

This is the normative description of the production-grade upgrade. The code in
`crates/` is the source of truth; this document explains the invariants a
deployment must preserve.

## Supply

* `MAX_SUPPLY = 100,000,000 NOCT`, stored as `u128` base units (8 decimals).
* Circulating supply is `total_minted - total_burned`. The hard cap applies to
  circulating supply, not to gross minted tokens.
* `State::begin_block` computes the epoch emission, clamps it to the remaining
  headroom, and only then adds it. A mint can never cross `MAX_SUPPLY`.
* Aggregate stake, reward pool, fee pool and burns are `u128`; per-account
  balances remain `u64` for wire compatibility.
* `nocturne genesis` is the only supported way to create a chain. It writes a
  signed genesis block and a validator set; there is no implicit devnet genesis
  in a public deployment.

## Tier-1 reputation

Every relay carries a `ReputationScore`:

```
score in 0..=1000, starts at 500
successful claim or healthy probe: +10
failed or challenged probe:        -100
selection weight = 50% + score/20
```

The uptime multiplier (`0` or `100`) applies on top of the reputation weight.
A relay with no samples is not punished for being new; it starts at 75% weight
and earns its way up.

## Geo/latency probes

A validator submits:

```
RecordProbe { relay, region, rtt_ms, epoch }
```

The probe is provisional for `GEO_PROBE_CHALLENGE_BLOCKS` (20 blocks). During
the window a different validator may submit:

```
ChallengeProbe { relay, epoch, observed_rtt_ms }
```

If the challenge measurement is above `GEO_PROBE_MAX_RTT_MS` (250 ms), the
reporter loses 5% of its stake, half is burned and half pays the challenger,
the relay's uptime multiplier becomes zero and its reputation falls. A probe
that survives the window raises reputation and sets the uptime multiplier to
100. Probes are one per relay per epoch and cannot be challenged after the
window.

This is a Tier-1 attestation, not a BGP/ASN proof. A production deployment
should run several independent probes and signed latency proofs.

## Regions and routing

`Region` is `Global`, `SG` or `EU`. `RegisterRelay` carries it; `OpenChannel`
must match it. A `Global` relay requires 2,500 NOCT stake; `SG` and `EU`
require 5,000 NOCT. Claims and settlements re-check the region minimum, so a
relay cannot unstake and keep earning. The devnet and wallet expose
`--region global|sg|eu`, and `/v1/relays` returns the region.

## Escrow settlement

Tier-2 clients sign cumulative vouchers. The relay settles the latest voucher
and the chain splits it 85% relay, 10% burned, 5% reward pool. The client
rejects an inflated receipt; the relay rejects an inflated voucher. Self-dealing
is negative-sum (15% loss per settlement).

## Durable relay WAL

Before submitting a claim or settlement the relay writes the signed
transaction to `data_dir/wal/<hash>.tx`. A successful RPC call removes it; an
outage leaves it and a background loop retries with the same transaction.
Nonces are allocated under the settlement mutex, so a retry cannot race a new
claim.

## Authentication

* Phrase unlock: `POST /v1/auth/unlock`, node derives the key and returns a
  one-hour signing token for the local UI.
* Decentralized auth: `GET /v1/auth/challenge` then `POST /v1/auth/verify`.
  The client signs `nocturne/auth:<challenge>` and sends address, public key
  and signature. The challenge is single use and expires in 60 seconds. The
  token is read-only because the node never holds the key.

## Network hardening

* All relay listeners in one process share a handshake replay cache.
* The TUN stack keys flows by the full four-tuple (source address/port,
  destination address/port).
* Android `nativeStop` sets a stop flag consumed by the TUN loop.

## Verification

```
cargo test --workspace --exclude nocturne-desktop   # 155 tests
cargo clippy --workspace --exclude nocturne-desktop --all-targets
./scripts/verify.sh                                 # 28 live checks
```

The live checks cover the free tunnel, SG premium escrow with the 85/10/5
split, the earnings endpoint, reputation/region in `/v1/relays`, and a genesis
bootstrap that starts with its validator.
