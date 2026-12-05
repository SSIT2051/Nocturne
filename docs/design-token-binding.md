# Design: binding a token to an identity

Status: proposed. The verifier hook exists (`TokenVerifier::verify_for`
receives `session.peer_identity`); the mint and the refusal do not.

## Why

A token is currently a string. Whoever copies it is the customer, and a
leaked token is indistinguishable from the rightful holder until it
expires. The relay already learns the client's static key during the
handshake, so the information needed to bind is present at the moment
the decision is made.

## Changes

1. **Mint.** `Sessions::unlock` already stores an `Identity` per token.
   Add `bound_address: Address` to the session record and expose it via
   `describe()`. No new storage.

2. **Carry.** `RpcVerifier::verify_for` sends the peer address to the
   node: `GET /v1/auth/check?address=<bech32>`. The handler reads it as
   an optional query parameter so older clients keep working.

3. **Decide.** In the handler, when the request carries an address and
   the session's bound address differs, answer `403 {"reason":
   "token is bound to another identity"}`. An address is optional only
   while the flag below is off.

4. **Enforce.** `RelayConfig` gains `require_bound_tokens: bool`,
   default false. When true, a check without an address is refused. The
   node turns it on for paid relays.

## Tests

- `bound_token_is_refused_for_another_identity` — mint for key A,
  present from key B, expect 403 and no session.
- `bound_token_is_accepted_for_its_owner` — same key, expect 200.
- `unbound_relay_still_accepts_bearer_tokens` — flag off, unchanged.

## Rollout

Ship with the flag off, log mismatches for one release, then turn it on
for relays that take payment. A bound token that fails to verify must
fail closed: no session, no receipt.

## What this does not fix

Binding stops token theft from granting access. It does not stop a
client from sharing its own key, and it does not make the token
unlinkable to the payment. Those need the identity layer that does not
exist yet.
