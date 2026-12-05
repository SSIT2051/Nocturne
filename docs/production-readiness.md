# Production readiness

What is proven, what is not, and what "done" means for each open item.
Nothing here is aspirational; every "proven" row has a test, a CI run or a
measurement behind it.

## Proven

| Area | Evidence |
| --- | --- |
| Tunnel, load and failure handling | 100-scenario matrix: 98 pass, the 2 failures reproduce without the tunnel |
| Token gating | relay refuses a request with no token; a funded token gets HTTP 200 |
| Receipt settlement | relay credited from a signed receipt; balance delta equals the receipt |
| Relay registration | live on devnet: transfer, stake to `MIN_RELAY_STAKE`, `relay registration submitted` |
| First-time transfers | `credit()` creates the recipient; ledger test |
| Funded account's first spend | `bind()` claims an unbound entry; ledger test |
| Phrase at rest | ChaCha20-Poly1305 under a 0600 device key; three tests |
| CI | nine build jobs green; CLI artifacts for four targets |

## Open, in the order they block production

| # | Requirement | State | What "done" means |
| --- | --- | --- | --- |
| 1 | Gossip and sync between nodes | Not started | Two nodes exchange blocks; a node that joins late reaches the same head |
| 2 | Token bound to client identity | Not started | A token minted for one static key is refused when another key presents it |
| 3 | Obfuscation | Not started | The wire is indistinguishable from ordinary TLS to a passive observer |
| 4 | Untrusted Wi-Fi | Not started | A captive portal cannot strip or rewrite the handshake |
| 5 | Split tunnelling and IPv6 parity | Partial: a bypass list and `block_ipv6` exist in the desktop profile, not in Android or web | The same policy object drives every client |
| 6 | Native shells | Not started; one egui/Tauri binary | GTK4, SwiftUI and WinUI front ends over the same engine |
| 7 | Release signing | Not started; APK is demo-signed | A key the maintainer holds signs every artifact, and the signature verifies |
| 8 | External audit | Not started | A third party publishes findings and they are closed |
| 9 | Multi-hop | Not started | A circuit of two or three relays, with the exit unable to see the entry |
| 10 | Physical Android device | Blocked: no hardware | Install, connect, browse, settle, on a real phone |
| 11 | Onboarding in every client | Partial | First run explains the model and produces a phrase on every platform |

## Known limits that are not bugs

- The public VPS exposes only SSH on 25490, so the relay is reachable through
  a forward, not directly.
- Devnet funds one client with 1000 NOCT, which is exactly the relay stake
  minimum; a second operator needs a second funding path.
- The `cli` workflow's `macos-13` job waits on a scarce runner; the other four
  artifacts publish normally.

## The honest summary

The tunnel and the money path work. The privacy properties that justify the
word "private" — gossip, obfuscation, multi-hop, binding — do not exist yet.
Nocturne is a hobby project with a working core, and this document is the list
of what stands between that and production.
