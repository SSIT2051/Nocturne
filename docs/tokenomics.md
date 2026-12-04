# Tokenomics

NOCT exists for one reason: to make it worth running a relay that carries other
people's traffic, and to make it expensive to run one badly.

Nothing here is an offer to sell tokens. There is no presale, no allocation to
investors, and no treasury in this repository.

## The three tiers

Nocturne is free by default. Tokens are optional, and they buy a different
service rather than access to the network.

| Tier | Who pays | What is paid for | Settlement |
| --- | --- | --- | --- |
| Tier 1, community | nobody | best-effort community relays | signed receipt, reputation only |
| Tier 2, premium | client | SG/EU exit capacity with an SLA | escrow channel and cumulative vouchers |
| Boosts / bids | token holders | relay selection weight and bandwidth priority | escrow, refunded on expiry |

A client that never touches the token still gets a working tunnel. A client that
wants a specific region and a measurable SLA opens a channel and pays for what
it actually used.

## Supply

| Parameter | Value |
| --- | --- |
| Hard cap | 100,000,000 NOCT |
| Decimals | 8 |
| Genesis | ~169,000 NOCT in the devnet fixture, configurable per network |
| Epoch | 720 blocks (~24h at 120s) |
| Block reward | none; emission is minted once per epoch |
| Epoch emission base | 500 NOCT, halving every 365 epochs |
| Epoch emission floor | 25 NOCT |
| Burn multiplier | 1.00 NOCT of verified burn unlocks 1.25 NOCT of emission |
| Community relay stake | 2,500 NOCT |
| Premium relay stake | 5,000 NOCT |
| Validator stake | 10,000 NOCT |
| Claim / settlement cap | 1,000 NOCT per relay per epoch |
| Unbonding | 100 blocks; 14 epochs for a registered relay |
| Base fee | burned, rises when the last block is more than 50% full |
| Priority fee | paid to the proposer |

`MAX_SUPPLY` is a `u128` hard cap on circulating supply, not on gross minted
tokens:
`circulating = total_minted - total_burned`. The chain tracks both counters and
`/v1/status` exposes `total_minted`, `total_burned`, `circulating_supply` and
`mintable_headroom`, so the cap cannot be exceeded even if the emission
thermostat runs at its maximum forever.

## Burn-and-mint equilibrium (BME)

Emission is not a fixed schedule that ignores reality. At the first block of
each epoch the chain mints

```
E_t = min( cap(t), E_min + alpha * B_{t-1} )
```

where `B_{t-1}` is the verified burn of the previous epoch, `alpha` is 1.25,
`E_min` is 25 NOCT and `cap(t)` halves every 365 epochs from 500 NOCT. The
minted amount is distributed to relays that carried verified paid bytes in the
previous epoch, weighted by bytes and by their uptime multiplier. If no relay
qualifies, the emission goes to the reward pool instead of being lost.

The result is a thermostat:

* no paid demand still pays the 25 NOCT bootstrap floor, so a young network can
  attract relays;
* paid demand burns 10% of every Tier-2 settlement, and that burn unlocks more
  emission next epoch;
* a busy network mints more, but never more than the decaying cap;
* a quiet network mints less, so supply does not inflate for no reason.

`epoch_burn` and `epoch_emission` are readable from `/v1/status`, so nobody has
to trust a dashboard.

## Tier-2 escrow channels

A premium tunnel is paid through a channel, not a per-session receipt:

1. The client opens a channel with a deposit and a region. The channel id is
   `hash(client, relay, nonce, region, deposit)`, so the client knows it before
   the transaction lands.
2. During the session the client signs cumulative payment vouchers. A voucher
   commits to the channel, the relay, the sequence number, the epoch and the
   cumulative bytes up and down. The amount is derived from the relay's
   advertised price, not chosen by the relay.
3. The relay acknowledges each voucher. Two acknowledgements for the same
   channel and sequence with different voucher ids are an equivocation proof.
4. The relay settles the latest voucher on chain. The settlement splits:

| Share | Destination |
| --- | --- |
| 85% | relay |
| 10% | burned |
| 5% | reward pool |

5. When the channel expires, the client closes it and gets back
   `deposit - settled`.

The client signs its own counters, so a relay cannot inflate a voucher. The
client also rejects receipts whose price or amount does not match the vouchers
it signed. If a relay equivocates, anyone can submit the two acknowledgements
and slash 50% of its stake; half of the slash is burned and half goes to the
whistleblower.

Self-dealing is negative-sum: a relay that pays itself through a channel it
controls loses 15% of every settlement. That is the invariant that makes the
escrow channel safe to open with a stranger.

## Regions and geo-attestation

Relays advertise a region: `global`, `SG` or `EU`. Premium regions require
5,000 NOCT stake. A client that asks for `SG` or `EU` can only open a channel to
a relay that advertises the matching region.

Validators submit `RecordProbe` transactions with a measured round-trip time.
A probe is provisional for 20 blocks. During that window another validator can
submit `ChallengeProbe` with its own measurement; a challenge that is still
above the 250 ms threshold slashes 5% of the reporter's stake, burns half and
pays the challenger the other half. The relay's uptime multiplier becomes zero
and its reputation falls. A healthy probe raises reputation and, once the
window closes, sets the uptime multiplier to 100.

Tier-1 claims never pay from the reward pool. They only move the relay's
`ReputationScore`, which starts at 500 and rises by 10 for each
successful claim or healthy probe, and falls by 100 for a failed or challenged
probe. It is clamped to 0..=1000. Selection weight is `50% + score/20`, so a
fresh relay starts at 75% and a perfect relay reaches 100%; the uptime
multiplier then applies on top. The full design is described in
[`depin-upgrade.md`](depin-upgrade.md).

## Boosting: demand with skin in the game

Locking NOCT behind a relay raises that relay's selection weight by up to 4x.
The lock is escrowed for one epoch and returned automatically, so boosting is a
bet on future demand rather than a purchase of the relay.

Boosters are paid for taking that bet: 40% of the *extra* revenue the boost
creates goes to them, straight out of the relay's receipts. A boost cannot take
more than half of a relay's income, which stops capital from capturing the
network's payments entirely.

## The bandwidth market

Users bid a price ceiling per mebibyte for the coming epoch. Each block the
chain clears the live bids against advertised capacity at a single uniform
price: the lowest price that still fits. Spare capacity pushes the clearing
price back to the floor; scarcity raises it. The clearing price, demand and
supply are all on chain and exposed at `/v1/market`.

Bids are escrowed. Replacing a bid refunds the old escrow instead of silently
keeping it. An expired bid returns its escrow automatically.

## Slashing

* **Double signing** a block burns the validator's stake.
* **Relay equivocation** (two conflicting voucher acknowledgements) burns half
  of the relay's stake and pays the other half to the whistleblower. The relay
  is removed from the registry and its channels are closed.
* **A relay below its region stake** cannot claim receipts or settle channels.
  This closes the "register, unstake, keep earning" hole.

## What is not here

There is no presale, no investor allocation, no treasury, no staking derivative
and no governance token. The only way to obtain NOCT is to earn it by carrying
traffic or to receive it from someone who did.
