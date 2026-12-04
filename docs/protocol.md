# Protocol

This document describes what Nocturne puts on the wire and on chain. It matches
the code in `crates/nocturne-wire`, `crates/nocturne-tunnel` and
`crates/nocturne-chain`.

## Identities

Every participant holds two keypairs:

| Key | Curve | Purpose |
| --- | --- | --- |
| Identity | Ed25519 | Signing, addresses, transactions, receipts |
| Static | X25519 | Long-term Diffie-Hellman for the handshake |

An address is derived from the identity public key and encoded with a checksum,
so a typo fails to parse instead of sending funds into the void:

```
noct1<base32 payload><checksum>

```

Ephemeral X25519 keys are generated per session and never reused.

## Handshake

One round trip, then two keys.

```
client                                              relay
  |-- ClientHello ----------------------------------->|
  |   version, eph_pub, static_pub, id_pub,          |
  |   timestamp, nonce, signature                     |
  |                                                   |
  |<------------------------------ ServerHello -------|
  |   version, eph_pub, static_pub, id_pub,           |
  |   timestamp, nonce, signature                     |
  |                                                   |
  |========== frames, ChaCha20-Poly1305 =============>|

```

The signature covers a transcript that includes both static keys, so a relay
cannot answer a hello meant for a different relay, and a client cannot be
tricked into accepting a substituted static key.

Key agreement mixes three Diffie-Hellman results, one of which uses each side's
ephemeral key, so a stolen static key alone does not decrypt recorded sessions:

```
dh1 = X25519(eph_client, static_relay)
dh2 = X25519(static_client, eph_relay)
dh3 = X25519(eph_client, eph_relay)

```

HKDF-SHA256 over `dh1 || dh2 || dh3` with the transcript hash as `info` yields
two directional keys. A counter-derived nonce per frame means a nonce is never
reused under the same key.

The relay refuses a hello whose timestamp is too far from its clock, which
bounds replay of a captured handshake.

## Frames

Each frame is a 4-byte big-endian length followed by a ChaCha20-Poly1305
ciphertext. Inside the ciphertext is a type byte and a payload:

| Type | Payload |
| --- | --- |
| `Connect` | target host and port, request id |
| `Data` | request id, bytes |
| `Close` | request id, reason |
| `Voucher` | cumulative payment voucher for an escrow channel |
| `VoucherAck` | relay acknowledgement of a voucher |
| `Receipt` | signed receipt |

The relay maps request ids to sockets. It refuses destinations in loopback,
private, link-local and multicast ranges unless the operator explicitly allows
them, which stops a relay from being used as a pivot into its own network.

## Receipts

A receipt is the accounting record for one session.

```
version, relay, client,
relay_pubkey, client_pubkey,
session_id, epoch,
bytes_up, bytes_down,
price_per_mb, issued_at,
relay_sig, client_sig

```

Both signatures cover the same message, which excludes the signatures
themselves. That ordering is what lets the client sign second without
invalidating the relay's signature.

`amount = ceil(total_bytes / 1 MiB) * price_per_mb`, computed identically on
both sides. A receipt that does not verify, that names a different relay, or
that claims a different epoch is rejected.

## Claims (Tier 1)

A claim is a transaction carrying a receipt. Validation, in order:

1. Both signatures verify against the embedded public keys.
2. `relay_pubkey` derives the relay address in the receipt.
3. The relay is registered and meets its region's minimum stake.
4. The receipt epoch is the current or previous epoch.
5. `amount` is within the per-epoch cap for that relay.
6. The receipt id has not been claimed before.

A free claim raises the relay's `ReputationScore`; it does not move NOCT from
the reward pool or from the client. Paid sessions settle through Tier-2 escrow
channels. A relay that has unstaked below its region minimum cannot claim.

## Payment vouchers and escrow channels (Tier 2)

A premium session is paid through a channel. The client opens the channel with
`OpenChannel { relay, region, deposit, duration_epochs }`. The channel id is
`BLAKE3("nocturne/channel" || client || relay || nonce || region || deposit)`,
so it is known before the transaction lands.

A `PaymentVoucher` commits to:

```
version, channel_id, session_id, epoch, seq,
bytes_up, bytes_down, amount,
client, relay, client_pubkey, client_sig
```

`session_id` is 32 bytes from the handshake transcript, and the signing domain
is exactly `NOCT_VOUCHER_V1`. The client signs it. `amount = ceil((bytes_up + bytes_down) / 1 MiB) *
price_per_mb`, using the relay's advertised price. The client, not the relay,
decides the counters, so a relay cannot inflate a voucher. The relay replies
with a `VoucherAck` over the same channel and sequence. Two different
acknowledgements for one sequence are an equivocation proof.

`SettleChannel { channel_id, voucher }` is submitted by the relay. It checks the
voucher signature, channel ownership, relay stake, price, sequence, amount,
epoch and the per-epoch cap, then splits the delta:

* 85% to the relay,
* 10% burned,
* 5% to the reward pool.

`CloseChannel` refunds `deposit - settled` to the client once the channel has
expired (or at any time if the relay submits it). `SlashRelay { proof }` accepts
two conflicting acknowledgements, slashes 50% of the relay's stake, burns half
of the slash, pays the other half to the whistleblower, removes the relay and
closes its channels.

Self-dealing is negative-sum by construction: a relay that pays itself loses
15% of every settlement.

## Regions

`Region` is `Global`, `SG` or `EU`. `RegisterRelay` carries it. `Global` relays
require 2,500 NOCT stake; `SG` and `EU` require 5,000 NOCT. A client that opens
an `SG` or `EU` channel can only target a relay advertising that region.
`RecordProbe { relay, region, rtt_ms, epoch }` is submitted by a validator. It
is provisional for 20 blocks. `ChallengeProbe { relay, epoch,
observed_rtt_ms }` is submitted by a different validator with a slower
measurement; it slashes 5% of the reporter's stake, zeroes the relay's uptime
multiplier and lowers its reputation. A probe that survives the window raises
reputation and sets the multiplier to 100.

The relay's `ReputationScore` starts at 500. A successful claim or healthy
probe adds 10; a failed or challenged probe subtracts 100. The score is clamped
to 0..=1000 and selection weight is `50% + score/20`.

## Transactions

```
SignedTx { tx: Tx { chain_id, nonce, kind, fee }, public_key, signature }

```

`chain_id` is mixed into the signature, so a transaction signed for a testnet
cannot be replayed on mainnet. Nonces are per account and strictly increasing.

Transaction kinds:

| Kind | Effect |
| --- | --- |
| `Transfer` | move balance |
| `Stake` | lock funds, gain voting weight |
| `Unstake` | begin unbonding; 100 blocks, or 14 epochs for a registered relay |
| `RegisterRelay` | publish endpoint, price, capacity, region and pinning keys |
| `ClaimRelay` | verify a countersigned receipt and raise relay reputation |
| `Boost` | lock tokens behind a relay for selection weight |
| `Bid` | escrow a bandwidth reservation at a price ceiling |
| `OpenChannel` | fund a Tier-2 escrow channel |
| `SettleChannel` | settle a cumulative payment voucher |
| `CloseChannel` | refund the unspent channel deposit |
| `SlashRelay` | prove relay equivocation and slash its stake |
| `RecordProbe` | validator geo/latency attestation |
| `ChallengeProbe` | challenge a provisional probe and slash a false reporter |

`RegisterRelay` requires `identity_key` to derive the sender address. A relay
therefore cannot advertise a key it does not control.

## Peer gossip and two-proxy paths

A node started with `--peer <url>` broadcasts proposed blocks, votes and
accepted transactions to its peers. `/v1/gossip/tx` accepts a signed
transaction from a peer, validates it, adds it to the mempool and rebroadcasts
once. `/v1/blocks/from/:height` lets a lagging node catch up.

`GET /v1/peers` returns the node's peer book plus the URL passed to
`--advertise`. Every node polls its peers' `/v1/peers` every three seconds and
merges new records, so one reachable seed is enough to join the network. The
peer book normalizes trailing slashes, rejects non-HTTP URLs, drops duplicates,
never adds the node's own advertised URL and caps the set at 64 peers.

Every advertised URL is a signed `PeerRecord`. It binds the URL to the node's
Ed25519 public key, its derived `noct1` address, a monotonic sequence number and
a signature over the canonical record. A receiving node verifies the signature
and address binding before adding the URL, and ignores a record whose sequence
is not newer than the one it already has. The legacy `peers` array is still
returned for operators, but discovery only merges verified `records`. A
malicious seed can withhold peers or advertise many identities it controls, but
it cannot inject an unsigned URL or take over another node's record.

A relay can forward a session to a second relay with `--upstream`. The entry
relay authenticates the client, opens a client session to the exit relay and
pumps frames between the two. The exit relay sees the entry relay as its client
and settles its own receipt; the entry relay issues the receipt the end client
countersigns. Chained sessions are free Tier-1 paths; they do not carry client
vouchers.

`nocturne validate` is a stateless validation server for a relay to submit
claims through. It verifies the transaction signature and forwards accepted
transactions to the node.

## Auth and read APIs

`POST /v1/auth/unlock` derives a key from a phrase on the node and returns a
one-hour token. `GET /v1/auth/challenge` and `POST /v1/auth/verify` implement
decentralized auth: the client signs `nocturne/auth:<challenge>` with its own
key, sends only the address, public key and signature, and receives a
read-only token. A challenge is single use and expires after 60 seconds.
`GET /v1/earnings/:address` returns balance, stake, lifetime relay earnings,
the current epoch, the reward pool, reputation and every escrow channel for
that address.

## Durable settlement

The relay writes every claim and settlement to a WAL before submitting it. A
successful RPC call removes the entry; an outage leaves it in place and a
background loop retries with the same signed transaction. Nonces are allocated
under the same settlement mutex, so retries cannot race a new claim.

## Bootstrap

`nocturne genesis --out DIR --phrase ... --account validator --stake 50000`
writes a genesis `chain.bin` and an optional validator key. `nocturne node
--data-dir DIR --key <seed>` starts from that file; there is no implicit
devnet genesis on a public deployment.

## Emission and fees

There is no per-block reward. At the first block of an epoch the chain mints

```
E_t = min(cap(t), 25 NOCT + 1.25 * burned_{t-1})
```

and distributes it to relays that carried verified paid bytes in the previous
epoch, weighted by bytes and uptime. If nobody qualifies it goes to the reward
pool. `cap(t)` halves every 365 epochs from 500 NOCT. The hard cap applies to
circulating supply, `total_minted - total_burned`.

Every transaction pays at least the current `base_fee`. The base fee is burned;
only the priority fee above it reaches the proposer. The base fee rises when the
previous block was more than 50% full and falls otherwise. This makes heavy use
deflationary instead of handing all fee revenue to the proposer.

## Blocks and consensus

A block carries a height, parent hash, timestamp, proposer, transaction root,
state root, fee total and the proposer's signature.

Proposer selection is stake-weighted and seeded by the parent hash:

```
score(v) = BLAKE3(parent_hash || height || v.address) weighted by stake

```

Any validator can verify who should have proposed a block without coordination.

Validators vote on blocks they have applied. A block is final when votes
representing two thirds of active stake have been seen. Votes are signed and
carry the height, so a validator that signs two different blocks at the same
height is provably equivocating; its stake is slashed to zero and burned.

State transitions are deterministic: applying the same blocks in the same order
yields the same state root. `apply_block` recomputes the root and rejects a
mismatch, which catches any divergence between nodes.

## Rewards

```
reward          = min(block_reward(height), cap - total_supply)
relay_pool     += reward * 20%
proposer       += reward * 80% + fees

```

Fees are not burned. Burned supply comes only from slashing.

## Two front ends, one tunnel

A browser cannot speak SOCKS5 without an extension, and forcing people to install
a system proxy is how private networks lose users. So the client listens twice:

* `nocturne socks` binds SOCKS5 on `127.0.0.1:1080` for apps that support it.

* The same process binds an HTTP proxy on `127.0.0.1:8080` and speaks `CONNECT`,
  which every browser understands.

Both hand the socket to the same `Session`, so accounting, receipts and relay
selection are identical. The HTTP front end only accepts `CONNECT`; it does not
rewrite plain HTTP, because rewriting means the proxy can read and alter pages.

## Logging in with a phrase

An identity is 32 bytes, and asking people to back up a hex string is asking
them to lose it. `nocturne keygen --phrase` derives both the signing key and the
X25519 static key with Argon2id (64 MiB, 3 passes) from words the user already
remembers, domain-separated per account name.

Nothing is stored: the same words produce the same address on any device, and
the node exposes `/v1/identity/derive` for the web UI to preview an address
before the user commits. The trade-off is honest - a weak phrase is a weak key,
which is why the minimum is 12 characters and the UI asks for four random words.

## Unlocking an account, not logging into a service

There is no account record anywhere. `POST /v1/auth/unlock` takes a phrase,
stretches it with Argon2id on the local node, and returns a bearer token that
lives for an hour:

```
POST /v1/auth/unlock  {"phrase": "...", "account": "browse"}
  -> {"token": "...", "address": "noct1...", "expires_at": 1796307198}

POST /v1/tx/boost     Authorization: Bearer <token>
  {"relay": "noct1...", "amount": 10000000000}

```

The token only unlocks endpoints that sign for the user - boost, bid - and it is
minted only for a caller that can already reach the node on loopback. The tab
holds the token, never the key.
