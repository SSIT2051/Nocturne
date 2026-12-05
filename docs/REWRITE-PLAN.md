# Full rewrite plan

What it takes to get from today's OpenVPN core back to the tree that existed
before the rewrite. Everything here is measured against
`legacy/pre-openvpn-rewrite`: 226 files — 10 crates, 4 apps, a 36-file web
app, a 9-file browser extension, 13 documents, deployment and CI.

Nothing in this list is done unless it is marked done.

## 1. Transport core (crates/nocturne-ovpn)

| # | Item | State | Notes |
|---|---|---|---|
| 1.1 | Framing, control packets, reliability, replay window | done | 58 unit tests |
| 1.2 | Key split, rotation, key ring, TLS 1.0 PRF | done | |
| 1.3 | ChaCha20-Poly1305 data channel | done | |
| 1.4 | TLS handshake inside control packets | done | loopback test |
| 1.5 | Key method 2 | done | loopback test |
| 1.6 | Data packets over the session | done | loopback test |
| 1.7 | Relay accept and forward | done | three-socket test |
| 1.8 | UDP link, timeouts, malformed-datagram refusal | done | |
| 1.9 | Retransmission timer and keepalive | **todo** | control packets are sent once; a lost datagram stalls the handshake |
| 1.10 | Renegotiation loop (key rotation on a timer) | **todo** | key split exists, the timer does not |
| 1.11 | Push request / push reply on the wire | **todo** | `parse_pushed` exists; nothing requests or receives it |
| 1.12 | AUTH_FAILED, restart, soft reset handling | **todo** | |
| 1.13 | Compression framing (stub + LZ4) | **todo** | must be refused by default, not silently accepted |
| 1.14 | `--float`, peer address migration | **todo** | |
| 1.15 | Interop against stock `openvpn` | **blocked** | no binary here |
| 1.16 | Packet-level interop vectors | **todo** | golden bytes from a real server |

## 2. Platform layer

| # | Item | State | Notes |
|---|---|---|---|
| 2.1 | `TunDevice` trait + simulated device | done | |
| 2.2 | `/dev/net/tun` open + `TUNSETIFF` | written, **untested** | needs root |
| 2.3 | Route/DNS parse and apply (argv asserted) | done | |
| 2.4 | Route/DNS against a live kernel | **blocked** | needs root |
| 2.5 | macOS `utun` adapter | **todo** | different device API entirely |
| 2.6 | Windows Wintun adapter | **todo** | needs the wintun DLL |
| 2.7 | Android `VpnService` adapter | **todo** | JNI + Kotlin side |
| 2.8 | iOS `NEPacketTunnelProvider` | **todo** | needs an Apple developer account |
| 2.9 | IPv6 inside the tunnel | **todo** | |
| 2.10 | Split tunnelling (include/exclude routes) | **todo** | |
| 2.11 | DNS leak protection, resolver restore on exit | **todo** | |
| 2.12 | Kill switch / firewall rules | **todo** | per platform |
| 2.13 | Captive portal detection | **todo** | |
| 2.14 | Obfuscation / tls-crypt-v2 | **todo** | |
| 2.15 | Multi-hop (chained relays) | **todo** | |

## 3. Crates deleted with the old tree

Legacy count in brackets. "port" means the old code exists at the tag and can
be adapted to the OpenVPN core; "rewrite" means it assumed the old WireGuard
tunnel and has to be redone.

| # | Crate | Purpose | Approach |
|---|---|---|---|
| 3.1 | `nocturne-wire` (6) | message framing between peers | port onto `session` |
| 3.2 | `nocturne-tunnel` (13) | tunnel state machine | **rewrite** — OpenVPN owns this now |
| 3.3 | `nocturne-wg` (3) | WireGuard handshake | **delete** — superseded by OpenVPN |
| 3.4 | `nocturne-crypto` (10) | key derivation, signatures | port — keep the primitives, drop the WG handshake |
| 3.5 | `nocturne-chain` (9) | ledger, blocks, consensus | port unchanged |
| 3.6 | `nocturne-node` (13) | relay node daemon | rewrite the tunnel half, keep chain/gossip |
| 3.7 | `nocturne-wasm` (2) | browser bindings | rewrite on top of the new session |
| 3.8 | `nocturne-mobile` (2) | mobile FFI | rewrite on top of the new session |
| 3.9 | `nocturne-tun` (5) | device abstraction | superseded by `tun.rs` |

## 4. Applications

| # | Item | Legacy | State |
|---|---|---|---|
| 4.1 | Desktop (Tauri) | `apps/desktop` | **not built** — port UI, swap the tunnel layer |
| 4.2 | Desktop native | `apps/desktop-native` | **not built** — port |
| 4.3 | Android app | `apps/android` (Kotlin, VpnService, UI) | **not built** — port UI, rewrite the tunnel service |
| 4.4 | Browser extension | `extension/` (manifest v3, popup, background) | **not built** — rewrite the proxy path |
| 4.5 | Web app | `web/` 36 files: landing, vpn, earn, crypto, explorer, network, onboarding, settings | **not built** |

## 5. Product surface inside the web app

| # | Item | State |
|---|---|---|
| 5.1 | Dark/light themes, Hydra-inspired design tokens | not built |
| 5.2 | Onboarding: welcome → secure/open-source/free → earn question → phrase → name | not built |
| 5.3 | Wallet creation, recovery phrase, keystore | not built |
| 5.4 | VPN screen: connect, server pick, live stats | not built |
| 5.5 | Earn screen: balance, boosts, streaks | not built |
| 5.6 | Market: buy/sell, order book, settlement | not built |
| 5.7 | Explorer: blocks, transactions, addresses | not built |
| 5.8 | Network: relay map, peer count, latency | not built |
| 5.9 | Settings parity: split tunnel, IPv6, obfuscation, captive portal, kill switch | not built |
| 5.10 | Monitoring dashboard | not built |

## 6. Token economy

| # | Item | State |
|---|---|---|
| 6.1 | Emission schedule, halving, dynamic distribution | not built |
| 6.2 | Proof-of-bandwidth accounting | not built |
| 6.3 | Boosts (multipliers, staking) | not built |
| 6.4 | Market and settlement | not built |
| 6.5 | Token-gated relay access (pay to connect) | not built |
| 6.6 | Relay payout accounting | not built |

## 7. Operations

| # | Item | State |
|---|---|---|
| 7.1 | Release signing (minisign / platform codesign) | not built |
| 7.2 | Reproducible builds | not built |
| 7.3 | CI beyond `cargo test` (clippy, fmt, audit, cross-builds) | not built |
| 7.4 | Packaging: deb, rpm, AppImage, MSI, DMG, APK, AAB | not built |
| 7.5 | Deployment (VPS, systemd, Docker) | legacy `deploy/` only |
| 7.6 | Node sizing, proxy access, scenario matrix docs | legacy docs exist |

## 8. Documentation

| # | Item | State |
|---|---|---|
| 8.1 | README, architecture, running | done |
| 8.2 | `protocol.md` | not written |
| 8.3 | `threat-model.md` | legacy version stale, needs rewrite for OpenVPN |
| 8.4 | `tokenomics.md`, `settlement.md`, `token-security.md` | legacy versions only |
| 8.5 | `android-release.md`, `platforms.md`, `production-readiness.md` | legacy versions only |
| 8.6 | `design-token-binding.md`, `node-sizing.md`, `proxy-access.md` | legacy versions only |

## 9. Security

| # | Item | State |
|---|---|---|
| 9.1 | Fuzz the control-packet decoder and stream reassembler | not done |
| 9.2 | Constant-time review of MAC and key comparison | not done |
| 9.3 | External audit | not possible from here |

## Order of work

1. Items 1.9–1.14: make the transport survive loss, renegotiate, and push
   configuration. Without these it cannot hold a real connection.
2. Items 1.15–1.16: prove it against stock OpenVPN. Everything downstream is
   wasted if the wire format is wrong.
3. Items 2.4–2.6: a desktop VPN that routes real traffic on Linux, macOS and
   Windows.
4. Items 3.1, 3.4, 3.5: restore the chain and crypto crates on the new core.
5. Items 6.1–6.6: the economy, on top of a working tunnel.
6. Items 4.1–4.5 and 5.x: the apps and the UI.
7. Items 7.x, 8.x, 9.x: release engineering and audit.

Steps 1 and 2 need a machine with root and an `openvpn` binary. Nothing above
step 3 is worth building until the transport has met a real peer.
