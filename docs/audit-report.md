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
| 15 | Medium | The Tauri desktop app and the CLI both produced `target/debug/nocturne`; `cargo test --workspace` left the GUI binary at the CLI path, so `verify.sh` launched a windowless GUI. | Tauri binary is `nocturne-desktop` (`[[bin]]` + `mainBinaryName`); verify removes and rebuilds the CLI before starting the devnet. | `verify.sh` 28/28 |
| 16 | Medium | The docs described a 21M fixed-halving token; the code had a demand-scaled per-block reward, and the two disagreed on supply, epoch length, relay stake and fees. | Docs now describe the implemented BME model, regions, escrow and slashing; `docs/depin-upgrade.md` is the normative spec. | `docs/tokenomics.md`, `docs/protocol.md`, `README.md` |
| 17 | Low | A relay could advertise a price and then claim a receipt for a different price. | `ClaimRelay` compares `receipt.price_per_mb` with the registered price (`ReceiptPriceMismatch`). | `a_relay_cannot_claim_a_different_price` |
| 18 | Low | The client accepted a receipt without checking the amount against the bytes it saw. | `Session::check_receipt` checks the price and tolerates only a 1 MiB rounding window. | `nocturne-tunnel` receipt tests |
| 19 | Low | The web `Status` type did not include the new fields, and the dashboard could not show circulating supply or epoch burn. | `types.ts`, `demo.ts` and the crypto page were updated. | `npm run build` |
| 20 | Info | The TUN stack was described as a stub in the initial review; in fact `nocturne-tun` has a full smoltcp TCP/IP stack, DNS-over-TCP and a scripted device. | Documented accurately; no code change needed. | `crates/nocturne-tun` tests |

## New protocol work

The upgrade adds, and tests:

* a hard cap on circulating supply and a burn-and-mint epoch emission;
* Tier-2 escrow channels with cumulative client-signed vouchers;
* the 85/10/5 settlement split (relay/burn/pool);
* region-tagged relays with region stake and region-matched channels;
* Tier-1 `ReputationScore`: claims raise it, failed probes lower it, and it
  scales relay selection weight between 25% and 100%;
* `RecordProbe` geo/latency attestations with a 20-block challenge window,
  `ChallengeProbe` slashing for false reporters, and an uptime multiplier;
* relay equivocation proofs and `SlashRelay`;
* base-fee enforcement and burn;
* atomic transaction application;
* an escrow-mode devnet (`--escrow`) and a live verify check for the 10% burn
  and the 85% relay share;
* `u128` supply accounting with a hard cap enforced at the mint site;
* a durable relay WAL that retries claims and settlements after an RPC outage;
* a `genesis` command that bootstraps a real validator set from a phrase;
* challenge-response authentication so a client can prove key ownership without
  sending a phrase to the node;
* a process-wide handshake replay cache shared by every relay listener;
* four-tuple TUN flow keys and a stop flag wired to Android `nativeStop`;
* a live web earnings view backed by `/v1/earnings/:address`, and desktop
  telemetry backed by signed receipts.

## Remaining risks

* No external audit. The handshake, ledger, voucher scheme and economics need
  one before mainnet.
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
  tests do not.

## How to reproduce

```bash
cargo test --workspace --exclude nocturne-desktop
cargo clippy --workspace --exclude nocturne-desktop --all-targets
./scripts/verify.sh
```

`verify.sh` runs 155 tests and 28 live checks, including the free tunnel, the
Tier-2 SG escrow settlement, the earnings endpoint and a genesis bootstrap.
