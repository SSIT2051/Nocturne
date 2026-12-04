# External audit scope

**Status: not completed.** This document defines the engagement scope and the
evidence a reviewer can reproduce. It is not an audit report and must not be
cited as one.

## Why an external audit is still required

The repository has a reproducible self-review (`docs/audit-report.md`), a live
end-to-end harness (`scripts/verify.sh`) and a multi-process consensus harness
(`scripts/multinode.sh`). Those catch regressions but cannot provide the
independence, adversarial review or sign-off that a mainnet launch needs.

## Scope

1. **Cryptography and wire protocol**
   - X25519/Ed25519 key derivation and domain separation.
   - Handshake transcript, replay cache and key confirmation.
   - AEAD framing, nonce construction and zeroization.
   - `PaymentVoucher` domain `NOCT_VOUCHER_V1`, 32-byte session ids and
     cumulative amount checks.
2. **Tunnel and relay**
   - SOCKS5 and HTTP CONNECT parsing, SSRF and private-address rejection.
   - Receipt countersignature and price/amount rounding.
   - Escrow voucher exchange, final-voucher drain and settlement idempotence.
   - Two-relay chaining and the stateless validation server.
3. **Ledger and consensus**
   - Transaction validation, nonce/fee handling and atomic application.
   - Supply cap, BME emission, burn accounting and `u128` arithmetic.
   - Proposer selection, vote threshold, finality and slashing.
   - Multi-process sync, peer backoff and `/v1/peers` discovery.
4. **Economics**
   - Tier-1 reputation-only claims.
   - Tier-2 85/10/5 split.
   - Booster share cap.
   - Relay unbonding and challenge windows.
5. **Clients and operations**
   - Desktop/Android hosted-claim WAL and nonce handling.
   - RPC authentication, CORS, rate limits and token handling.
   - Peer discovery poisoning and peer-book limits.
   - Release packaging, checksums, Sigstore bundles and provenance.
   - Tauri, Android emulator and operator onboarding paths.

## Reproducible evidence

```bash
cargo test --workspace --exclude nocturne-desktop   # 174 tests
cargo clippy --workspace --exclude nocturne-desktop --all-targets
cargo fmt --all -- --check
cargo audit
./scripts/verify.sh                                # 36 live checks
./scripts/multinode.sh                             # consensus plus discovery
```

The CI workflow `.github/workflows/build.yml` additionally builds the Tauri
AppImage, smoke-tests it headless, builds the native Compose APK with
`arm64-v8a` and `x86_64`, boots that APK on an API 30 AOSP x86_64 emulator, and
publishes a tag release with `SHA256SUMS`, GitHub build-provenance attestations
and keyless Sigstore bundles. `docs/operators.md` is the operator onboarding
path.

## Out of scope

- Mainnet economic calibration.
- Legal and regulatory review.
- Hosted infrastructure operated by third parties.
- Physical-device testing on real Android hardware (CI boots the APK on an
  emulator).

## Required deliverables from an auditor

- Findings with severity, affected commit and reproduction.
- A statement on the cryptographic constructions and the consensus safety
  argument.
- A retest report after fixes.
- A public summary that the maintainers can link from the README.
