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
2. ~~A credential in the relay handshake.~~ — **relay half done**: there is a
   `TunnelFrame::Auth { token }` frame, and `RelayConfig::authorize` takes a
   `TokenVerifier` that the relay consults before it dials anything. A session
   that skips the frame or presents a rejected token is closed with an
   `Error { code: 2 }` frame and never reaches the network.
   The client half is done too: `ClientConfig::token` makes `Session::open`
   send `Auth` before `Connect`.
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

All three pieces exist and are wired: `nocturne relay --require-token` installs
an `RpcVerifier` that asks the node, the relay refuses a session without a
token or with one the node rejects, and a client carrying `ClientConfig::token`
sends the frame before `Connect`. Without the flag the relay behaves exactly
as before, which is what the devnet and the tunnel tests use.

Both paths are covered by tests in `crates/nocturne-tunnel/tests/e2e.rs`:
`gated_relay_refuses_a_client_without_a_token` (no token, and a token the
verifier rejects, both get a SOCKS failure) and
`gated_relay_admits_the_right_token` (the accepted token reaches the echo
server). The client CLI can present one: `nocturne socks --token <bearer>` (or
`NOCTURNE_TOKEN`), threaded into `ClientConfig::token`.

## Proven end to end

Run against a live node, a relay started with `--require-token`, and the real
`RpcVerifier`:

- no token → `relay rejected the connection: authentication required`
- token from `POST /v1/auth/unlock` for the funded devnet client → HTTP 200
  through the tunnel

That exercise found a real bug: the SOCKS front end built its `ClientConfig`
with `token: None` while the HTTP front end passed the flag through, so a
token-bearing user was still refused.
