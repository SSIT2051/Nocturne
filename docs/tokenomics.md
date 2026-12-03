# Tokenomics

NOCT exists for one reason: to make it worth running a relay that carries other
people's traffic, and to make it expensive to run one badly.

Nothing here is an offer to sell tokens. There is no presale, no allocation to
investors, and no treasury in this repository.

## Emission is a thermostat

There is no fixed schedule that ignores reality. Each block carries a supply
schedule that reads how much traffic the network actually carried and moves
between two bounds:

| Traffic last epoch | Emission |
| --- | --- |
| 0 | 50% of the schedule |
| 1 TiB | 100% |
| above | capped |

So an unused network mints slowly and a busy one pays for the capacity it
consumed. The schedule *is* the incentive to show up: `emission_pct` and
`epoch_bytes` are both readable from `/v1/status`, so nobody has to trust a
dashboard.

Two more levers keep the supply honest:

* **A base fee that burns.** Every transfer pays a base fee that scales with how
  full the last block was. It is destroyed, not paid to the validator, so heavy
  use removes NOCT from circulation instead of handing it to whoever proposed
  the block.

* **A hard cap.** `MAX_SUPPLY` cannot be exceeded even if the thermostat runs at
  its maximum forever.

Inflation therefore answers demand, fees subtract from supply, and neither can
run away unobserved.

## Boosting: demand with skin in the game

Locking NOCT behind a relay raises that relay's selection weight by up to 4x.
The lock is escrowed for one epoch and returned automatically, so boosting is a
bet on future demand rather than a purchase of the relay.

Boosters are paid for taking that bet: 40% of the *extra* revenue the boost
creates goes to them, straight out of the relay's receipts. A boost cannot take
more than half of a relay's income, which stops capital from capturing the
network's payments entirely.

## The bandwidth market

Prices are discovered, not announced. Users submit bids - a price ceiling per
mebibyte and a size - and every block the chain clears them against the capacity
relays advertise:

- bids are sorted from highest to lowest and filled until capacity runs out;
- every accepted bid pays the same price, the lowest one that still fits;

- nothing is bid, or plenty of capacity is spare, and the price falls back to
  the floor of one base unit per mebibyte.

Demand above supply raises the price, extra capacity lowers it, and both are
readable from `/v1/market`. That is what makes the valuation move on its own:
it is a function of who wants bandwidth and who is selling it, not of a schedule
somebody chose in advance.

The clearing price is also the honest answer to "what is NOCT worth?". It is the
marginal price of the thing the token buys.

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
