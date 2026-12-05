# Nocturne

Private internet access, settled on chain. A peer-to-peer relay network written
in Rust, with its own ledger so the people who carry your traffic get paid
without an account, an invoice or a middleman.

Nocturne is a working prototype, not a hardened product. Read
[Status](#status) before you rely on it for anything that matters.

```
   your device                relay                     destination
  ┌──────────┐   X25519 +   ┌──────────┐   plain TCP   ┌───────────┐
  │  client  │  ChaCha20    │  relay   │──────────────►│  server   │
  │  SOCKS5  │─────────────►│  egress  │◄──────────────│           │
  └────┬─────┘   receipts   └────┬─────┘               └───────────┘
       │                         │
       │ signed claim            │ signed claim
       ▼                         ▼
  ┌────────────────────────────────────────┐
  │  Nocturne chain (NOCT)                 │
  │  stake · registry · rewards · finality │
  └────────────────────────────────────────┘

```

## Why another tunnel

Most VPNs ask you to trust a company. Tor asks you to accept latency and no
incentive for exits. Nocturne tries a third position:

- **No account, no logs.** Identities are Ed25519 keypairs. The relay learns an
  address and a session, never a name.

- **Paid in proportion to work.** Relays earn NOCT for bytes they actually
  forward, proven by receipts both sides sign.

- **Verifiable, not advertised.** Relay keys and prices live on chain. A client
  pins the key it got from the registry, so a swapped relay is detected.

- **Boring cryptography.** X25519, Ed25519, HKDF-SHA256, ChaCha20-Poly1305 and
  BLAKE3 from well-reviewed Rust implementations. No custom primitives.

- **One codebase, every platform.** The same Rust core powers the CLI, the
  desktop shell, and (via WebAssembly) the browser extension.

## What works today

| Piece | State |
| --- | --- |
| Wire protocol: handshake, framing, receipts | Working, unit and integration tested |
| Tunnel: relay, SOCKS5 client front end, DNS policy | Working, end-to-end tested |
| Ledger: accounts, staking, relay registry, rewards, reputation, finality, slashing | Working, 40 tests |
| Node: HTTP RPC, proposer and voter loops, devnet orchestrator | Working |
| Wallet CLI: balance, transfer, stake, register relay, claim | Working |
| Web interface (Next.js, live RPC, real earnings view) | Working |
| Public testnet (3 validators, signed peer discovery, finality) | Working; 30-minute soak, 120/120 samples, see `docs/testnet-proof.md` |
| Production-candidate deployment (`/v1/metrics`, soak harness) | Working, see `docs/production-deployment.md` |
| Browser extension (MV3, SOCKS5 switch) | Working, needs a local node |
| Desktop shell (Tauri 2) | Code complete, needs Tauri system deps |
| WASM crypto core | Builds for `wasm32-unknown-unknown` |
| Audit | None. Do not use for real anonymity yet |

## Quickstart

```bash

# 1. Build
cargo build --release

# 2. Bootstrap a real chain, or start a complete local network:

#    three validators, one relay, one SOCKS5 front end, one RPC endpoint.
./target/release/nocturne devnet
#    or, for a persistent single-validator network:
./target/release/nocturne genesis --out ./data/genesis \
  --phrase "your four word phrase" --key-out ./data/genesis/validator.key
./target/release/nocturne node --data-dir ./data/genesis \
  --key "$(cat ./data/genesis/validator.key)"

# 3. In another terminal, browse through it.
curl --socks5-hostname 127.0.0.1:1080 https://example.com

# 4. Watch the chain
curl -s http://127.0.0.1:8545/v1/status | jq

```

`devnet` prints the generated keys. Everything lives in `./data/devnet`; delete
that directory to start over.

### Run the interface

```bash
cd web
npm install
npm run dev      # http://localhost:3000

```

The interface reads `http://127.0.0.1:8545` and falls back to clearly labelled
sample data when no node is running.

### Run the pieces by hand

```bash

# Identities
nocturne keygen                       # prints an Ed25519 seed and X25519 seed

# A validator node (RPC on :8545, 12s blocks)
nocturne node --key <seed> --data-dir ./data/node

# An exit relay, advertising itself on chain
nocturne wallet register-relay \
  --key <relay-seed> --rpc http://127.0.0.1:8545 \
  --endpoint 203.0.113.10:9000 --price-per-mb 1000 --capacity-mbps 200 --region eu
nocturne relay --key <relay-seed> --listen 0.0.0.0:9000 --price-per-mb 1000

# A client front end pinned to that relay's keys
nocturne socks \
  --relay 203.0.113.10:9000 \
  --relay-identity <ed25519 hex from /v1/relays> \
  --relay-static   <x25519 hex from /v1/relays>

```

## How a session works

1. The client reads `/v1/relays` and picks a relay by price or capacity.
2. It performs a mutually authenticated handshake: ephemeral X25519, a
   signature over the transcript by both identities, HKDF to two directional
   ChaCha20-Poly1305 keys.
3. SOCKS5 `CONNECT` requests become tunnel frames. The relay opens the TCP
   connection and refuses private, loopback and link-local destinations.
4. On teardown the relay signs the byte counters, the client countersigns, and
   both sides hold the same receipt.
5. Tier 1: the relay claims the receipt. A free claim raises the relay's
   reputation and is not paid from the reward pool.
   Tier 2: the client signs cumulative vouchers against an escrow channel and
   the relay settles them on chain (85% relay, 10% burned, 5% pool).

Full detail: [`docs/protocol.md`](docs/protocol.md).

## The token

NOCT is the unit that makes relaying worth doing. It is not sold, and this
repository contains no sale mechanism.

| Parameter | Value |
| --- | --- |
| Supply cap | 100,000,000 NOCT circulating |
| Decimals | 8 |
| Epoch | 720 blocks (~24h at 120s) |
| Block reward | none; one epoch emission |
| Epoch emission | `min(cap, 25 + 1.25 * burned_last_epoch)` NOCT |
| Emission cap | 500 NOCT, halving every 365 epochs |
| Community relay stake | 2,500 NOCT |
| Premium relay stake | 5,000 NOCT |
| Validator stake | 10,000 NOCT |
| Claim / settlement cap | 1,000 NOCT per relay per epoch |
| Tier-2 split | 85% relay, 10% burned, 5% reward pool |
| Unbonding | 100 blocks for stake; 14 epochs for a registered relay |
| Base fee | burned; rises when the last block is >50% full |
| Priority fee | paid to the block proposer |

Emission is a burn-and-mint thermostat: verified Tier-2 burn unlocks the next
epoch's emission, which is paid to the relays that carried verified paid bytes.
There is no per-block reward. The hard cap applies to circulating supply
(`total_minted - total_burned`), and `/v1/status` exposes both counters.

Free community traffic still works without a token. Premium SG/EU exits are
paid through escrow channels; a relay that equivocates is slashed. See
[`docs/depin-upgrade.md`](docs/depin-upgrade.md) for the full protocol upgrade.

Full detail: [`docs/tokenomics.md`](docs/tokenomics.md).

## Security model

**Protects against**

- A passive ISP or Wi-Fi operator seeing which sites you visit.
- A relay reading your traffic: it sees ciphertext and a destination host.

- A relay lying about how many bytes it forwarded: it cannot produce your
  signature.

- A client lying about usage: it cannot produce the relay's signature.
- A relay substituting its key: clients pin the key from the registry.

- Replay of a receipt on another chain or in another epoch.
- Double signing by a validator: stake is slashed to zero.

**Does not protect against**

- A global passive adversary correlating both ends of a session.
- A compromised endpoint, browser or operating system.

- A malicious relay that also controls the destination server.
- Traffic analysis of timing and volume.

- Anyone who has your seed.

Full detail: [`docs/threat-model.md`](docs/threat-model.md).

## Repository layout

```
crates/
  nocturne-crypto/   hashing, AEAD, KDF, identities, addresses, receipts
  nocturne-wire/     handshake and length-delimited encrypted frames
  nocturne-tunnel/   relay, client, SOCKS5 front end, egress policy
  nocturne-chain/    accounts, transactions, blocks, consensus, rewards
  nocturne-node/     RPC, validator loops, devnet, wallet, CLI
  nocturne-wasm/     browser bindings for the crypto core
web/                 Next.js interface (static export)
extension/           Manifest V3 browser extension
apps/desktop/        Tauri 2 shell around the web export
apps/desktop-native/ native Rust client for Linux, macOS and Windows (no webview)
apps/android/        native Android client (Kotlin + Compose + VpnService)
docs/                protocol, threat model, tokenomics, upgrade spec

```

## Development

```bash
cargo test --workspace --exclude nocturne-desktop   # 178 tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p nocturne-wasm --target wasm32-unknown-unknown --release
./scripts/multinode.sh                    # three independent nodes converge
NOCTURNE_SKIP_BUILD=1 ./scripts/desktop-smoke.sh   # Tauri under Xvfb

cd web && npm install && npm run build    # static export in web/out

```

The ledger and the tunnel are tested end to end: `crates/nocturne-chain/tests/ledger.rs`
drives real blocks and votes, and `crates/nocturne-tunnel/tests/e2e.rs` runs a
relay, a SOCKS5 client and an echo server over real sockets.

## Two front ends

```
nocturne devnet

#   SOCKS5 proxy   socks5://127.0.0.1:1080

#   HTTP proxy     http://127.0.0.1:8080

```

The HTTP front end speaks `CONNECT`, which every browser understands, so nothing
has to be installed to browse through a relay. Both front ends share the same
session code, so accounting and receipts are identical.

## Download

Every push builds all four surfaces and publishes them to
[releases](https://github.com/SSIT2051/Nocturne/releases):

| Platform | Package |
| --- | --- |
| Linux | `.deb`, `.rpm`, `.AppImage`, portable `.tar.gz` |
| macOS | `.dmg` (Apple silicon; build on an Intel mac for x86) |
| Windows | `.msi`, `-setup.exe` |
| Android | `.apk` from `apps/android` (arm64-v8a, x86_64), built in CI |

The Android app in `apps/android` is a native build, not a wrapped webview:
Compose draws the interface and `NocturneVpnService` feeds a `VpnService`
descriptor to the smoltcp stack in `nocturne-tun`. To build it locally:

```bash
cargo ndk -t arm64-v8a -t x86_64 \
  -o apps/android/app/src/main/jniLibs \
  build -p nocturne-mobile --release
cd apps/android && gradle assembleDebug
```

Tag releases publish `SHA256SUMS`, GitHub build-provenance attestations and
keyless Sigstore bundles for every artifact. `scripts/sign-platform-artifacts.sh`
runs the native Android, Windows and macOS signing tools; a full run with test
identities is recorded in `docs/platform-signing-proof.md`. Trusted
distribution still needs the owner's Authenticode, Apple Developer ID and
Android release certificates, so SmartScreen and Android may warn until those
are configured.

The AppImage bundles the interface, the Rust shell, WebKit and GTK inside one
squashfs image, so it does not depend on a particular distribution's layout. It
needs FUSE 2 (`libfuse2` on Debian and Ubuntu, `fuse2` on Fedora) plus the
three libraries every desktop already has: the EGL loader (`libegl1`), the font
stack (`libfontconfig1`) and glibc. GTK, WebKit and 201 support libraries
travel inside the image, so no GTK or WebKit package is needed on the host and
nothing is tied to a distribution's file layout. On hosts without FUSE run
`./Nocturne_*.AppImage --appimage-extract-and-run`. The
`linux-x86_64.tar.gz` is the same tree unpacked, so it runs from any directory
with no FUSE at all: `tar xzf Nocturne_*_linux-x86_64.tar.gz && ./AppRun`.

## Escrow channels and regions

`nocturne devnet --escrow` opens a paid channel from the devnet client to the
devnet relay and requires a voucher for every session. The relay settles the
latest voucher on chain; the devnet log prints the channel id and the
settlement amount. `--rpc-token` (or `NOCTURNE_RPC_TOKEN`) gates every mutating
RPC call behind a bearer token when the node is exposed beyond loopback.

Relays advertise `global`, `SG` or `EU` (the devnet and wallet accept
`--region sg` or `--region eu`). A client that asks for a premium region can
only open a channel to a relay advertising that region. Validators submit
`RecordProbe` transactions; a provisional probe can be challenged for 20
blocks, a false reporter is slashed, and a relay above the 250 ms latency
threshold earns no epoch emission. Relay claims, relay settlements and hosted
desktop/mobile claims are written to a durable WAL before submission and
retried after a crash or an RPC outage.

## Boosting and the market

Two things make the token do work rather than sit in a wallet:

* **Boost.** Lock NOCT behind a relay and its selection weight rises, up to 4x.
  Boosters earn 40% of the extra revenue they create, paid from the relay's own
  receipts and capped so a boost can never take more than half.

* **Market.** Users bid a price ceiling per mebibyte; every block the chain
  clears those bids against advertised capacity at a single uniform price. No
  demand means the floor, scarce capacity means a higher price, and `/v1/market`
  reports what it cleared at.

## Unlock

`POST /v1/auth/unlock` takes four words, derives the key on the local node and
returns an hour long token. The browser tab holds the token, never the key, and
`/v1/tx/boost` and `/v1/tx/bid` sign on the user's behalf. For decentralized
auth, `GET /v1/auth/challenge` plus `POST /v1/auth/verify` lets a client prove
key ownership with a signature; the resulting token is read-only because the
node never holds the signing key.

## Two-proxy and validation topology

A relay can forward every session through a second relay:

```bash
nocturne relay --listen 127.0.0.1:9000 --key <seed> --rpc http://127.0.0.1:8545 \
  --upstream 127.0.0.1:9001 \
  --upstream-identity <exit ed25519 hex> --upstream-static <exit x25519 hex>
```

A stateless validation server can sit between relays and the node:

```bash
nocturne validate --listen 127.0.0.1:8600 --rpc http://127.0.0.1:8545
nocturne relay ... --validation-server http://127.0.0.1:8600
```

`validate` checks transaction and voucher signatures, then forwards accepted
transactions to the node's self-authenticating gossip route. It holds no keys
and no chain state, and it works when the node requires an RPC bearer token.

## Status

The code paths in this repository are production-hardened, but mainnet is still
gated by an independent audit. Specifically:

- No independent external security audit of the protocol, handshake, ledger or
  voucher scheme yet. `docs/audit-report.md` is a reproducible self-review,
  `docs/external-audit.md` is the audit scope,
  [`docs/audit-handoff.md`](docs/audit-handoff.md) is the engagement-ready
  handoff and [`docs/audit-rfp.md`](docs/audit-rfp.md) is the request for
  proposal; none of them substitutes for a third-party engagement.
- A public three-validator deployment is live with signed peer discovery,
  finality, Prometheus metrics and a sustained soak harness. It is a
  production candidate, not mainnet: `docs/production-deployment.md` and
  [`docs/mainnet-readiness.md`](docs/mainnet-readiness.md).
- `scripts/security-scan.sh` runs `cargo audit` and `cargo deny` on every pull
  request. This is independent tooling, not an audit.
- Platform-native signing is implemented and proven with test identities.
  Trusted Windows, macOS and Android signatures still need owner certificates.
- Physical Android-device testing is blocked: no device is attached to the
  maintainer environment. `.github/workflows/physical-android.yml` runs the
  smoke test on a self-hosted device runner.
- `cargo audit` reports no vulnerabilities. Four transitive crates are
  unmaintained and one desktop-only advisory is unreachable; these are recorded
  in `docs/audit-report.md`.
- Block, vote and transaction gossip run over the `--peer` RPC links. Three
  independent node processes, each with its own chain file, converge and
  finalize in `scripts/multinode.sh` (also run by `verify.sh`). Peer health uses
  exponential backoff and latency tracking. Nodes discover peers through
  `/v1/peers`: seed a node with one reachable peer and it learns the rest.
  Advertised peers are signed `PeerRecord`s that bind the URL to an Ed25519
  identity, so a seed cannot inject an unsigned peer URL.
  Operator onboarding, TLS, systemd and the production checklist are in
  [`docs/operators.md`](docs/operators.md).
- Relay claims, settlements and hosted desktop/mobile claims use the shared
  `nocturne-wal` durable queue.
- The relay registry trusts the endpoint a relay advertises.
- The browser extension needs the local daemon; it does not tunnel on its own.
- `apps/desktop-native` is the shipping desktop client on Linux, macOS and
  Windows: one Rust binary per platform (winit + glow + egui), no webview, the
  tunnel in-process. CI tests it, builds it on all three systems and launches
  it under Xvfb on Linux. `apps/android` is the native phone client and
  `apps/desktop` is the Tauri shell that still packages the web export. CI
  builds the AppImage, smoke-tests it headless, builds the native APK with both
  ABIs and boots it on an API 30 emulator. See `docs/platforms.md`.
- On Android only TCP and DNS are forwarded; UDP (including QUIC) is dropped so
  nothing leaves the device unsealed. Apps fall back to TCP.

The next milestones are a light client for mobile, owner-supplied platform
certificates, a physical Android-device run and an external audit of the
handshake, receipt and voucher logic.

## License

MIT. See [`LICENSE`](LICENSE).
