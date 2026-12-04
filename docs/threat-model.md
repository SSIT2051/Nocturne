# Threat model

What Nocturne defends, against whom, and where the walls stop. Written to be
read by someone deciding whether to trust it.

## Assets

1. **Destination privacy.** Which host and port a client connects to.
2. **Content privacy.** The bytes exchanged with that host.
3. **Identity privacy.** Which keypair a client uses, and whether two sessions
   belong to the same person.
4. **Money.** A client's balance and a relay's earnings.
5. **Ledger integrity.** Nobody spends coins they do not have, and nobody mints
   coins outside the schedule.

## Adversaries

### A1 — Passive network observer (ISP, hotel Wi-Fi, carrier)

Sees packet sizes, timings and endpoints of the client's connection to a relay.

*Mitigated.* The session to the relay is encrypted with ChaCha20-Poly1305 under
keys derived from ephemeral X25519. The observer learns that you talk to a
relay, not what you say through it.

*Residual.* The observer learns the relay's address and the volume and timing of
traffic. That is enough to fingerprint a pattern of use.

### A2 — Malicious relay

Carries the session, sees destination host and port, can drop, delay or modify
frames.

*Mitigated.* The relay cannot read frame contents; modification fails the AEAD
tag. The relay cannot inflate its bill, because the client signs the byte
counters. The relay cannot swap its identity, because clients pin the key they
read from the chain and the handshake signature covers it.

*Residual.* The relay learns which destinations a client reaches and when. It
can refuse service, and it can correlate a session with traffic it sees leaving
for the destination. A single relay is a single point of observation. The
optional `--upstream` path chains two relays, but the entry relay still sees the
client and the exit relay still sees the destination.

### A3 — Malicious client

Uses a relay without paying, or forges usage to inflate reputation.

*Mitigated.* A receipt needs the relay's signature, which the client cannot
produce. Free claims are capped per relay per epoch, deduplicated by receipt id,
and pay nothing; they only move reputation. Paid traffic settles through escrow.

*Residual.* A client can consume bandwidth and simply never claim, leaving the
relay unpaid for that session. Relays should price accordingly or require
prepayment; this version does not.

### A4 — Byzantine validator

Proposes invalid blocks, withholds votes, or equivocates.

*Mitigated.* Every block is validated deterministically, including the state
root. Two conflicting signatures at one height are proof of equivocation, and
the stake is slashed to zero and burned.

*Residual.* A coalition holding more than one third of stake can stall finality.
One holding more than two thirds can finalize conflicting histories. Nocturne
has no slashing for censorship or liveness faults yet.

### A5 — Chain observer

Reads every transaction and block.

*Mitigated.* Addresses are public keys, not identities. Claims reveal that a
relay was paid, not who used it. Sessions and receipts live off chain; only the
claim is published.

*Residual.* Linkability. Reusing one address for staking and for claiming ties
those activities together. Amounts and timings are public.

### A6 — Local attacker on the client machine

Reads process memory or the seed file.

*Not mitigated.* Keys are held in memory while the process runs. There is no
hardware-backed keystore, no memory encryption beyond the OS, and no protection
against a compromised browser extension host.

## Out of scope

- **Global passive adversary.** Correlating ingress and egress at many points
  defeats a single-hop design. Nocturne does not claim to resist this.
- **Endpoint compromise.** If the destination server or your device is owned,
  the tunnel is irrelevant.
- **Traffic analysis.** Timing and volume patterns are visible to the relay and
  to observers on both sides.
- **Legal and jurisdictional risk.** Running an exit relay has consequences in
  many jurisdictions. That is an operator decision, not a protocol property.

## Design decisions and their reasons

**Single hop, not onion routing.** Three hops would hide the destination from
each relay, at the cost of latency and a much harder incentive design. Nocturne
optimises for usable speed with a paid, accountable relay. Onion routing is a
compatible future layer, not a replacement.

**Receipts instead of traffic accounting at the relay.** A relay that both
measures and bills can inflate. Two signatures mean neither side can.

**Reward pool instead of per-session payment.** Paying per session would require
the client to hold a balance and sign every teardown, which leaks timing and
adds latency. Pooled rewards decouple payment from the session.

**Stake to register.** A relay with stake at risk is more expensive to run as a
throwaway observation point, and slashing gives the network a way to punish
provable misbehaviour.

**Boring primitives.** Every primitive comes from a maintained Rust
implementation. The risk lives in composition, so each composition has a test
that pins its behaviour.

## Known weaknesses

- No audit. Assume the handshake and the receipt logic contain bugs.
- Gossip exists for blocks, votes and transactions, but one process still
  holds each validator set. "Decentralised" is a design property, not yet a
  deployment property.
- The relay registry trusts advertised endpoints and capacities.
- No cover traffic, no padding, no timing obfuscation.
- The browser extension depends on a local daemon; it is a switch, not a tunnel.
