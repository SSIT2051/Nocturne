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

## Claims

A claim is a transaction carrying a receipt. Validation, in order:

1. Both signatures verify against the embedded public keys.
2. `relay_pubkey` derives the relay address in the receipt.
3. The relay is registered and meets the minimum stake.
4. The receipt epoch equals the current epoch.
5. `amount` is within the per-epoch cap for that relay.
6. The receipt id has not been claimed before.

Payment comes from the reward pool, not from the client's balance, so a client
cannot be drained by a forged receipt and a relay cannot mint tokens.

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
| `Unstake` | begin unbonding, funds return after 100 blocks |
| `RegisterRelay` | publish endpoint, price, capacity and pinning keys |
| `ClaimReceipt` | pay a countersigned receipt from the reward pool |

`RegisterRelay` requires `identity_key` to derive the sender address. A relay
therefore cannot advertise a key it does not control.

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
