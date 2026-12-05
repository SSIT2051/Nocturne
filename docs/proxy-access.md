# Token-gated proxy access (design, not yet implemented)

Today `/v1/auth/unlock` returns a bearer token that gates boost and bid calls
on the node. The relay does **not** check it: anyone who can reach
`--listen` gets forwarded. This document is the design for closing that, and
it is written down because the gap is real, not because it is finished.

## What exists

- `nocturne-node/src/auth.rs` — `Session` store, `unlock(phrase, account)`
  returns a token and its expiry.
- `nocturne-node/src/rpc.rs` — `POST /v1/auth/unlock`, and the bearer check
  used by the boost and bid routes.
- `nocturne-tunnel` — the relay handshake carries the client's identity but
  no credential.

## What is missing

1. ~~A way for the relay to ask the node "is this token valid, and does this
   account have credit?"~~ — **done**: `GET /v1/auth/check` with the bearer
   token returns `{address, balance, expires_at, authorized}`, where
   `authorized` is `balance > 0`. Verified against a running devnet: no token
   is 401, an unfunded phrase is `authorized: false`, the funded devnet client
   is `authorized: true` with a balance.
2. A credential in the relay handshake. The sealed handshake already proves
   possession of the client identity, so the cheapest correct design is to
   have the client include its bearer token inside the first sealed frame and
   have the relay verify it once per session, not per packet.
3. Refusal semantics: a session with no token or a zero balance is closed
   before any bytes are forwarded, with a distinct reason so the client can
   tell "pay up" from "network down".

## Why per session and not per packet

Per-packet checks would put an RPC round trip or a shared cache lookup in the
data path. A session is already authenticated by the handshake; the token adds
authorisation. Checking once at open, and re-checking on a timer for
long-lived sessions, keeps the data path free of policy.

## What this does not fix

- Settlement. A token proves an account exists and has credit; it does not
  move NOCT from the client to the relay. That needs the receipt submission
  path, which is still missing.
- Replay. Tokens are bearer tokens with an expiry; a stolen token works until
  it expires. Short expiries and binding the token to the client identity are
  the next refinement.

## Status

Half implemented. The node can now answer the question a relay needs to ask
(`/v1/auth/check`), with the three cases verified live. The relay still does
not ask it: the credential is not yet carried in the handshake, so the relay
continues to forward any client that completes it.
