# Is the token system secure

Review of `crates/nocturne-node/src/auth.rs` and the relay gate.

## What is right

- Tokens are 24 bytes from `getrandom`, hex encoded: 192 bits. Guessing one
  is not a threat model, it is a rounding error.
- Tokens are minted only by the node, only on `/v1/auth/unlock`, and the
  session map is pruned on every mint, so expired entries do not accumulate.
- Expiry is checked on lookup, not only at mint.
- `lock` revokes, and the relay checks the token once per session rather than
  per packet, so a revoked token cannot be used by an established session
  forever — only until that session ends.

## What is weak

1. **No rate limit on `/v1/auth/unlock`.** A passphrase can be guessed as fast
   as the RPC accepts requests. This is the one real hole: 192-bit tokens are
   irrelevant if the thing that mints them can be brute forced.
2. **Bearer semantics.** A token is not bound to the client identity that
   presents it, so anyone who reads it can spend the account's balance. On
   loopback that is acceptable; over a network it is not.
3. **Lookup is not constant time.** A `HashMap` lookup on 192 random bits is
   not a practical timing target, but it is not a deliberate defence either.
4. **The relay trusts the node's answer for the session's lifetime.** A client
   whose balance runs out mid-session keeps its session until it closes.
