# Nocturne audit report

This report covers the workspace as it stood before the DePIN upgrade and the
fixes that landed with it. It is a code and design review, not a substitute for
an external security audit.

## Scope

Rust crates: `nocturne-crypto`, `nocturne-wire`, `nocturne-tunnel`,
`nocturne-tun`, `nocturne-mobile`, `nocturne-chain`, `nocturne-node`,
`nocturne-wasm`; the Next.js web client, the Tauri shell, the desktop-native
engine, the Android app, `scripts/verify.sh`, and the docs.

## Findings and fixes

| # | Severity | Finding | Fix | Verification |
| --- | --- | --- | --- | --- |
| 1 | High | SSRF: `is_public_ip` treated `::ffff:127.0.0.1` as public because it only inspected IPv6 ranges. A relay could be pivoted into its own loopback/RFC1918 network. | Mapped IPv6 is unwrapped and judged by the embedded IPv4 (`net.rs`). | `nocturne-tunnel` SSRF matrix, live `verify.sh` loopback check |
| 2 | High | Transfers to an address that had never sent a transaction failed with `InsufficientBalance`: `credit` required an existing account. | `credit` creates the account; `bind` accepts a zero pubkey and binds on first send. | `transfer_to_unseen_address_succeeds` |
| 3 | High | The base fee was never enforced. A transaction could pay zero while the chain advertised a base fee, and the "burn" was not guaranteed. | `apply_tx` rejects `fee < base_fee` (`FeeTooLow`); the base fee is burned, only the tip reaches the proposer. | `base_fee_is_enforced_and_burned` |
| 4 | High | A relay could `Unstake` and keep claiming receipts or settling channels, so stake was not actually at risk. | Claims and settlements re-check the region minimum (`InsufficientRelayStake`). | `unstaked_relay_cannot_settle_or_claim` |
| 5 | High | Bid escrow was lost on re-bid: the old escrow was not refunded, and a replacement bid was charged twice. | Replacing a bid refunds the previous escrow before inserting the new one. | `rebidding_refunds_the_old_escrow` |
| 6 | High | `apply_tx` debited the fee and value, then validated the action. A rejected action left the sender's balance and nonce mutated. | Every action-specific check runs before the debit; the commit is atomic. | `invalid_transaction_leaves_the_sender_untouched` |
| 7 | High | The supply cap ignored burns (`MAX_SUPPLY - total_supply`), so a slash could allow over-minting. | Cap applies to circulating supply (`total_minted - total_burned`); `mintable_headroom` clamps emission. | `epoch_emission_scales_with_verified_burn` |
| 8 | Medium | Relay bandwidth capacity was divided by 8 twice, understating supply eightfold. | `relay_epoch_capacity_bytes` returns the correct byte count. | `capacity_is_not_off_by_eight` |
| 9 | Medium | `nocturne-mobile` still used `mpsc::Sender<Receipt>` while the tunnel had moved to `Settlement`; the workspace did not build. | Mobile now drains `Settlement`. | `cargo check -p nocturne-mobile` |
| 10 | Medium | RPC CORS was `permissive()`, so any web page could call a local node. | CORS is a localhost/Tauri allowlist. | `rpc.rs` review |
| 11 | Medium | Argon2 ran on the async runtime and there was no rate limit; a remote caller could stall the node or brute-force a phrase. | `derive`/`unlock` use `spawn_blocking`; a per-IP token bucket allows 5 per minute. | `rpc.rs` review, `AppState::rate` |
| 12 | Medium | Mutating RPC routes had no authentication when the node was exposed beyond loopback. | Optional `--rpc-token` / `NOCTURNE_RPC_TOKEN` bearer token on every mutating route; a token is generated if the RPC binds non-loopback without one. | `rpc.rs`, `main.rs`, web `rpc.ts` |
| 13 | Medium | `/v1/status` recomputed the full state root on every call. | Cached root refreshed on persist. | `AppState::state_root` |
| 14 | Medium | Relay claim nonce used `load` then `fetch_add` from concurrent session tasks, so two settlements could sign the same nonce. | Claims and settlements serialize through a mutex and load/increment inside it. | `relay_node.rs` review |
| 15 | Medium | The Tauri desktop app and the CLI both produced `target/debug/nocturne`; `cargo test --workspace` left the GUI binary at the CLI path, so `verify.sh` launched a windowless GUI. | Tauri binary is `nocturne-desktop` (`[[bin]]` + `mainBinaryName`); verify removes and rebuilds the CLI before starting the devnet. | `verify.sh` 35/35 |
| 16 | Medium | The docs described a 21M fixed-halving token; the code had a demand-scaled per-block reward, and the two disagreed on supply, epoch length, relay stake and fees. | Docs now describe the implemented BME model, regions, escrow and slashing; `docs/depin-upgrade.md` is the normative spec. | `docs/tokenomics.md`, `docs/protocol.md`, `README.md` |
| 17 | Low | A relay could advertise a price and then claim a receipt for a different price. | `ClaimRelay` compares `receipt.price_per_mb` with the registered price (`ReceiptPriceMismatch`). | `a_relay_cannot_claim_a_different_price` |
| 18 | Low | The client accepted a receipt without checking the amount against the bytes it saw. | `Session::check_receipt` checks the price and tolerates only a 1 MiB rounding window. | `nocturne-tunnel` receipt tests |
| 19 | Low | The web `Status` type did not include the new fields, and the dashboard could not show circulating supply or epoch burn. | `types.ts`, `demo.ts` and the crypto page were updated. | `npm run build` |
| 20 | Info | The TUN stack was described as a stub in the initial review; in fact `nocturne-tun` has a full smoltcp TCP/IP stack, DNS-over-TCP and a scripted device. | Documented accurately; no code change needed. | `crates/nocturne-tun` tests |
| 21 | High | Tier-1 free traffic still paid relays from the reward pool, so free claims could drain emission. | `apply_claim` now records the receipt and raises reputation only; no balance or pool debit. | `a_countersigned_receipt_raises_reputation_without_paying`, live verify |
| 22 | High | Per-account balances were `u64` while aggregate supply was `u128`, so a large balance could overflow or truncate. | `Account.balance`, `State::balance`, RPC responses and every cast are `u128`. | `cargo test --workspace` |
| 23 | High | A registered relay could unbond after the generic 100-block period and escape the receipt/channel challenge window. | `RELAY_UNBONDING_BLOCKS = 14 * EPOCH_BLOCKS`; registered relays use it on `Unstake`. | `relay_unbonding_takes_fourteen_epochs` |
| 24 | Medium | `PaymentVoucher` used an ad-hoc domain and a 16-byte session id. | Signing domain is exactly `NOCT_VOUCHER_V1`; `session_id` is 32 bytes end to end. | `voucher_uses_the_exact_domain_and_32_byte_session_id` |
| 25 | Medium | The client had no explicit inflated-voucher rejection test. | Added `client_rejects_inflated_voucher`, exercising `check_against` before countersigning. | `nocturne-crypto` tests |
| 26 | Medium | The live checks covered SG escrow but not EU routing. | `verify.sh` runs a second escrow devnet with `--region eu` and checks region, tunnel, burn, relay share and earnings. | `verify.sh` 35 checks |
| 27 | Medium | Hosted desktop and mobile relays drained settlements without submitting claims. | Both now fetch the nonce and fee, sign `ClaimRelay`/`SettleChannel`, and POST to the node. | `cargo check -p nocturne-native`, `cargo check -p nocturne-mobile` |
| 28 | Medium | Transactions submitted to one node did not reach peers. | `/v1/gossip/tx` validates, deduplicates and rebroadcasts; `submit_tx` also broadcasts. | `nocturne-node` tests |
| 29 | Medium | The design had no two-proxy or validation-server topology. | `RelayConfig::upstream` forwards frames through a second relay; `nocturne validate` is a stateless validation server. | `two_relay_chain_carries_traffic`, validation tests |
| 30 | Critical | There is still no independent external audit or mainnet deployment proof. | Still an open blocker. The repository carries reproducible self-audit evidence, a published audit scope and a public three-validator testnet run, but none of these substitutes for a third-party audit or a mainnet ceremony. | `docs/audit-report.md`, `docs/external-audit.md`, `docs/testnet-proof.md` |
| 31 | High | Hosted desktop and mobile claims were submitted but not durable: a crash or an RPC outage lost the settlement. | New `nocturne-wal` content-addressed queue. Desktop and Android persist `TxKind` before submission, retry every two seconds and remove only after acceptance; nonces are fetched at submission time. | `nocturne-wal` tests, `cargo check -p nocturne-native`, `cargo check -p nocturne-mobile` |
| 32 | Medium | Peer sync and gossip hammered every configured peer with no health state. | `PeerManager` tracks consecutive failures, exponential backoff (1s to 60s) and latency; sync, block/vote gossip and transaction gossip skip backed-off peers. | `peer::tests` |
| 33 | High | Consensus was only exercised with three validators in one process. | `genesis --validators N --key-dir` creates a multi-validator chain. `scripts/multinode.sh` starts three independent node processes, each with its own chain file, and proves height convergence and finality. | `scripts/multinode.sh`, `verify.sh` |
| 34 | Medium | Tauri and Android runtimes were not exercised in this environment. | The Tauri shell builds after installing WebKit/GTK and stays up under Xvfb. CI builds the AppImage, smoke-tests it headless, builds the native Compose APK with both ABIs and uploads it. | `cargo check -p nocturne-desktop`, `xvfb-run`, `.github/workflows/build.yml` |
| 35 | High | A public network had no discovery path: every node needed a static list of every peer. | `PeerBook` plus `/v1/peers` and a discovery loop. A node seeded with one reachable peer learns the rest; `--advertise` publishes a signed `PeerRecord` binding the URL to the node's Ed25519 key and `noct1` address. Receivers verify the signature, address and sequence before merging. The peer set is deduplicated, URL-normalized and capped. | `peer::tests`, `scripts/multinode.sh` discovery assertion, public testnet record verification |
| 36 | Medium | The Android APK was built but never booted, so a JNI or Compose startup failure could reach users. | CI installs the native APK on an API 30 AOSP x86_64 emulator, launches `MainActivity`, asserts it is the resumed activity and fails on an `AndroidRuntime` fatal exception. | `.github/workflows/build.yml` `android-native` job |
| 37 | Medium | Release packages had no checksums, signatures or provenance. | Tag builds publish a `SHA256SUMS` manifest, GitHub build-provenance attestations and keyless Sigstore bundles for every artifact. The release job verifies each bundle before publishing. | `.github/workflows/build.yml` `release` job |
| 38 | Low | Operators had no onboarding runbook for keys, TLS, seeds, systemd, monitoring and upgrades. | Added `docs/operators.md` with a genesis ceremony, node startup, discovery, firewall/TLS, relay registration, systemd unit, upgrade procedure and production checklist. | `docs/operators.md` |
| 39 | High | A node bound to a public interface required an RPC bearer token on `/v1/vote` and `/v1/block`, so peer validators could not gossip votes and the public network never finalized. | Vote and block gossip are now accepted without the local bearer token; both payloads are already signed and validated by the chain. Mutating wallet and auth routes still require the token. | public testnet `height=35 finalized=35`, `scripts/public-testnet.sh` |
| 40 | Medium | The project had no public deployment proof. | `scripts/public-testnet.sh` starts three independent validators with a release binary, verifies signed peer records and finality, and supports public HTTPS seed URLs. A recorded run is in `docs/testnet-proof.md`. | `docs/testnet-proof.md` |
| 41 | High | Outbound peer and wallet HTTP calls used `reqwest::Client::new()` with no deadline. A peer that accepted a connection and stopped responding could block the proposer loop indefinitely; the public testnet stalled at height 1640 while all three processes remained alive and answered RPC. | A shared client sets a 2s connect timeout and a 5s request timeout. All node gossip, sync, discovery, wallet and validation calls use it. | `http::tests::a_peer_that_never_responds_times_out`, testnet resumed from 1640 to 1679 after restart |
| 42 | High | Finality could advance past the local head. `add_vote` finalized any height with two-thirds stake, including a height the node had not applied, and `apply_block` then rejected every missing block at or below `finalized_height` as `Finalized`. A node that saw future votes was permanently stranded: the public testnet's second validator reported height 3605 with finalized 3610 and stopped advancing. | Future votes are stored but only finalized once the local block exists; `try_finalize` requires the winning hash to match the local block at that height; `apply_block` rejects only blocks at or below the local head, so a node can catch up through an already-finalized range. | `finality_does_not_run_ahead_of_the_local_head`, `finality_ignores_a_fork_the_node_does_not_have`, `a_node_catches_up_through_a_height_it_already_finalized`; live node2 recovered from 3605 to 3615 after restart |
| 43 | Medium | The node had no stable monitoring surface and the public deployment had no sustained soak. A finality or peer regression could only be seen by polling `/v1/status` by hand. | `GET /metrics` and `/v1/metrics` expose Prometheus gauges for height, finalized height, finality lag, finality ahead, validators, peers, mempool, relays, channels, uptime and build version. `scripts/soak-testnet.py` samples every public endpoint, writes CSV/JSON and fails on a stall, finality lag, a validator drop or a peer drop. | `docs/production-deployment.md`, 30-minute public soak |
| 44 | Medium | Platform-native signing had no executable path, only a checklist. | `scripts/sign-platform-artifacts.sh` aligns and signs the APK with `apksigner`, signs the Windows CLI/installer/MSI with `osslsigncode` and timestamps, and signs the macOS app/DMG with `rcodesign`. `SIGN_MODE=owner` signs only configured platforms and never falls back to a test identity. A full run is recorded in `docs/platform-signing-proof.md`. | `docs/platform-signing-proof.md`; owner certificates still required for trusted distribution |
| 45 | Medium | There was no physical Android-device path. | `.github/workflows/physical-android.yml` runs the existing smoke test on a self-hosted `linux,android` runner, downloads a release APK, installs it, asserts the resumed activity, captures a screenshot and logcat, and uploads the evidence. | workflow definition; blocked in this environment because `adb devices` is empty |

## New protocol work

The upgrade adds, and tests:

* a hard cap on circulating supply and a burn-and-mint epoch emission;
* Tier-2 escrow channels with cumulative client-signed vouchers;
* the 85/10/5 settlement split (relay/burn/pool);
* region-tagged relays with region stake and region-matched channels;
* Tier-1 `ReputationScore`: claims raise it, failed probes lower it, and it
  scales relay selection weight between 50% and 100%;
* `RecordProbe` geo/latency attestations with a 20-block challenge window,
  `ChallengeProbe` slashing for false reporters, and an uptime multiplier;
* relay equivocation proofs and `SlashRelay`;
* base-fee enforcement and burn;
* atomic transaction application;
* an escrow-mode devnet (`--escrow`) and a live verify check for the 10% burn
  and the 85% relay share;
* `u128` supply accounting with a hard cap enforced at the mint site;
* a durable relay WAL that retries claims and settlements after an RPC outage;
* public peer discovery through `/v1/peers`, a deduplicated peer book and a
  one-seed bootstrap path;
* keyless Sigstore signatures, build-provenance attestations and checksums for
  every release artifact;
* a `genesis` command that bootstraps a real validator set from a phrase;
* challenge-response authentication so a client can prove key ownership without
  sending a phrase to the node;
* a process-wide handshake replay cache shared by every relay listener;
* four-tuple TUN flow keys and a stop flag wired to Android `nativeStop`;
* a live web earnings view backed by `/v1/earnings/:address`, and desktop
  telemetry backed by signed receipts;
* reputation-only Tier-1 claims, `u128` per-account balances, 14-epoch relay
  unbonding, the exact `NOCT_VOUCHER_V1` domain and 32-byte session ids;
* EU escrow live checks, transaction gossip, hosted claim submission, a
  two-relay chained path and a stateless validation server;
* a shared `nocturne-wal` durable queue for relays and hosted clients;
* a peer health manager with exponential backoff and latency tracking;
* multi-validator genesis and a three-process consensus check.

## Remaining risks

* No external audit. The handshake, ledger, voucher scheme and economics need
  one before mainnet. This document is a self-review and cannot substitute for
  it.
* The BME parameters (1.25 multiplier, 500/25 NOCT curve) are a starting point,
  not a calibrated market.
* Tier-1 geo-attestation is validator-reported. It has a challenge window and
  a reputation score, but it is not a BGP/ASN proof; a colluding validator set
  can still misreport. Multiple independent probes and signed latency proofs
  remain future work.
* Relay equivocation slashing has no bonded reporter or appeal period yet.
* The chain file has no version byte; a format change requires a migration.
* The mempool is in memory and there is no fee market for inclusion order.
* A paid session that spans more than one epoch boundary must refresh the
  voucher epoch; the devnet channel config is static.
* The desktop Tauri build requires system WebKit/GTK libraries; the CLI and
  tests do not. CI installs them and smoke-tests the AppImage headless.
* CI boots the native APK on an API 30 AOSP x86_64 emulator, but there is no
  physical-device test on real Android hardware.
* Release artifacts have checksums, provenance attestations and keyless
  Sigstore bundles, but platform-native signing still needs the owner's
  Authenticode, Apple and Android release certificates.
* Peer discovery is authenticated with signed `PeerRecord`s, but a seed can
  still withhold peers or advertise many identities it controls. The peer book
  is bounded and deduplicated; seed reputation and independent seed sets remain
  operational work.
* The public deployment has a three-validator topology and a sustained soak,
  but it is not a mainnet ceremony, an independent-operator seed fleet or
  economic traffic.
* Platform-native signing is implemented and proven with test identities; the
  release is still not trusted by SmartScreen, Gatekeeper or Android until the
  owner supplies the certificates.

## How to reproduce

```bash
cargo test --workspace --exclude nocturne-desktop   # 178 tests
cargo clippy --workspace --all-targets -- -D warnings
cargo audit                                        # no vulnerabilities
./scripts/verify.sh                                # 35 live checks
```

`cargo audit` reports no vulnerabilities. It reports four unmaintained
dependencies (`bincode`, `chrono`, `paste`, `ttf-parser`) and one ignored
advisory for `webbrowser 0.8.15`; see `.cargo/audit.toml`. `curve25519-dalek`
and `smoltcp` were upgraded to remove the two actual vulnerabilities.

`verify.sh` runs the workspace tests and 35 live checks, including the free
tunnel, reputation-only Tier-1 claims, SG and EU escrow settlement, the
earnings endpoint, the web build and a genesis bootstrap.
