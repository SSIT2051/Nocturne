# Production readiness

Live checklist. Baseline verified on `4166a7e` (main == origin/main):
`build` 9/9 green, `cli` 5/5 artifacts green, `cargo test` on the six core
crates 123 passed, 0 failed.

## Verified

| Item | Evidence |
| --- | --- |
| Tunnel under load | 100-scenario matrix, 98 pass; the 2 failures reproduce without the tunnel |
| Token gate | no token refused, funded token 200, via the real `RpcVerifier` |
| Token bound to identity | `verify_for` refuses a token presented by another key; 403 on mismatch; 2 tests |
| Receipt settlement | balance delta equals the receipt amount |
| Relay registration | live on devnet: fund, stake 1000 NOCT, register accepted |
| Ledger | first-time credit and first-spend key binding fixed, both tested |
| Phrase at rest | ChaCha20-Poly1305 under a 0600 device key; 3 tests |
| Builds | 9 CI jobs, 5 CLI artifacts, all green on `4166a7e` |

## Open, in dependency order

Order matters: multi-hop is meaningless with one node, and signing is
meaningless while the protocol still moves.

1. **Gossip and sync** — peer discovery, block propagation, fork choice, a
   late joiner reaching head. Blocks 2, 3 and the multi-node devnet.
2. **Multi-node devnet** — a second operator funded independently of the
   single 1000 NOCT client; today devnet cannot host two relays.
3. **Multi-hop circuits** — entry/middle/exit, exit blind to entry.
4. **Obfuscation** — wire indistinguishable from ordinary TLS to a passive
   observer.
5. **Untrusted Wi-Fi** — captive portal cannot strip or rewrite the handshake.
6. **Client parity** — one policy object for split tunnelling and IPv6 across
   desktop, Android and web.
7. **Onboarding** — first-run explanation and phrase creation in every client.
8. **Monitoring** — relay health, chain height, settlement failures.
9. **Release signing** — maintainer-held key, signed artifacts, published
   fingerprint. Deferred until the protocol stops changing.
10. **Physical Android** — install, connect, browse, settle on hardware.
11. **External audit** — third party, findings closed.

## External dependencies

- Provider-side NAT/firewall to expose the relay port; only 25490 is reachable.
- A second independently reachable node for real gossip testing.
- A maintainer-held signing key.
- A physical Android device.
- An independent auditor.

## Not claimed

Security, privacy, anonymity and production readiness. None of the four is
proven, and passing tests do not prove that a multi-hop network hides
anything.
