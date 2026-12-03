# Tokenomics

NOCT exists for one reason: to make it worth running a relay that carries other
people's traffic, and to make it expensive to run one badly.

Nothing here is an offer to sell tokens. There is no presale, no allocation to
investors, and no treasury in this repository.

## Supply

| Parameter | Value |
| --- | --- |
| Cap | 21,000,000 NOCT |
| Decimals | 8 (1 NOCT = 100,000,000 units) |
| Initial block reward | 50 NOCT |
| Halving interval | 210,000 blocks |
| Relay share per block | 20% |
| Proposer share per block | 80% + fees |

Emission halves every 210,000 blocks. At the intended 12 second block time that
is roughly 29 days per halving and about 21 halvings before the reward reaches
one unit. The schedule sums to just under the cap; the final blocks mint the
remainder so supply converges on exactly 21,000,000.

The genesis block seeds the initial accounts so a new network can start without
a faucet. Those balances are visible in the genesis state.

## Where the money comes from

A relay is paid from the **reward pool**. Twenty percent of every block reward
flows into that pool; claims draw it down.

```
block reward 50 NOCT
  ├── 40 NOCT  proposer
  └── 10 NOCT  reward pool ──► relays, per countersigned receipt
```

This has three consequences worth being explicit about:

1. A relay cannot be paid more than the network minted that epoch. Inflation is
   the ceiling on total relay income.
2. A client pays nothing on chain. The cost of using the network is the relay's
   price, settled from the pool, so a client needs no balance to browse.
3. Fees are separate: they go to the proposer and do not enter the pool.

## Pricing

Relays advertise `price_per_mb` in the smallest unit per mebibyte, bounded by
the chain to `1 ..= 10,000,000`.

`amount = ceil(bytes / 1 MiB) * price_per_mb`

At the default 1,000 units per MiB, one NOCT buys about 100 MiB.

## Claim limits

| Limit | Value | Why |
| --- | --- | --- |
| Per relay per epoch | 1,000 NOCT | bounds a compromised relay |
| Receipt reuse | rejected | each id pays once |
| Epoch match | required | a receipt is only valid in its epoch |
| Signature check | both sides | neither party can forge |

An epoch is 7,200 blocks, about a day at 12 seconds. The cap means a relay that
somehow forged receipts could still only take 1,000 NOCT per day, which is
smaller than the damage a full drain would do.

## Staking

| Role | Minimum | Unbonding |
| --- | --- | --- |
| Validator | 10,000 NOCT | 100 blocks (~20 min) |
| Relay | 1,000 NOCT | 100 blocks (~20 min) |

Stake does two jobs: it weights proposer selection, and it is the collateral
behind good behaviour. A validator that signs two blocks at the same height has
its entire stake slashed to zero and burned. That is the only mechanism that
removes NOCT from circulation.

Unbonding exists so that stake cannot be withdrawn between the moment a fault is
committed and the moment it is proven.

## Governance

There is none yet. Parameters are constants in `crates/nocturne-chain/src/params.rs`
and changing them requires shipping a release. On-chain parameter voting is a
future milestone; pretending otherwise would be dishonest.

## What NOCT is not

- Not a claim on revenue or equity.
- Not redeemable by the authors.
- Not a stablecoin: the only thing backing it is the demand for relayed
  bandwidth and the cost of producing it.
- Not useful if nobody runs relays. The token is a coordination tool, and it
  fails if the network fails.
