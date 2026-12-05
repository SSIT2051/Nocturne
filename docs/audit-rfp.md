# Request for proposal: independent security audit

**Status: ready to send. No firm has been engaged and no audit report exists.**
This document is the request-for-proposal package for an independent review of
Nocturne. It is not an audit report and must not be cited as one.

## Project

Nocturne is a Rust privacy DePIN network: a custom proof-of-stake ledger, a
relay/tunnel data plane, a stateless validation server, and Tauri, Android and
web clients. The code is in `SSIT2051/Nocturne`.

## Engagement

| Item | Value |
| --- | --- |
| Fixed revision | tag `v0.1.1-rc6`, commit `73a478f` (or the latest signed release tag) |
| Language | Rust, TypeScript, Kotlin |
| Duration | 3-5 weeks including a retest window |
| Team | At least two reviewers with Rust and applied-cryptography experience |
| Access | Repository, CI logs, evidence bundle, public testnet endpoints |
| Output | Private report, then a public summary approved by both parties |

## Scope

1. **Cryptography and wire protocol**
   - X25519/Ed25519 derivation, domain separation and key confirmation.
   - Handshake transcript, replay cache and session binding.
   - AEAD framing, nonce construction and zeroization.
   - `NOCT_VOUCHER_V1` voucher domain, 32-byte session ids and cumulative
     amount checks.
2. **Tunnel and relay**
   - SOCKS5/HTTP CONNECT parsing, SSRF and private-address rejection.
   - Receipt countersignature, price/amount rounding and settlement idempotence.
   - Escrow voucher exchange, final-voucher drain and two-relay chaining.
3. **Ledger and consensus**
   - Transaction validation, nonce/fee handling and atomic application.
   - Supply cap, BME emission, burn accounting and `u128` arithmetic.
   - Proposer selection, vote threshold, finality and slashing.
   - Multi-process sync, peer backoff and signed peer discovery.
4. **Economics**
   - Tier-1 reputation-only claims, tier-2 85/10/5 split and booster cap.
   - Relay unbonding and challenge windows.
5. **Clients and operations**
   - Desktop/Android hosted-claim WAL and nonce handling.
   - RPC authentication, CORS, rate limits and token handling.
   - Peer discovery poisoning and peer-book limits.
   - Release packaging, checksums, Sigstore bundles, platform signing and
     provenance.
   - Tauri, Android emulator and operator onboarding paths.

## Out of scope

- Mainnet economic calibration and market design.
- Legal, regulatory and tax review.
- Third-party hosting providers.
- Physical Android hardware (the repository provides a self-hosted device
  workflow, but no device is attached in the maintainer environment).

## Evidence package

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --exclude nocturne-desktop
cargo audit
cargo deny check
./scripts/verify.sh
./scripts/multinode.sh
./scripts/security-scan.sh /tmp/nocturne-security
python3 scripts/soak-testnet.py --url <seed1> --url <seed2> --minutes 30
./scripts/audit-bundle.sh
```

The bundle contains the tracked source, test and live-check logs, dependency
audit output, the public deployment evidence, the signing report and the
open blockers. `docs/external-audit.md`, `docs/threat-model.md` and
`docs/audit-handoff.md` define the scope and evidence.

## Deliverables

- Findings with severity, affected commit, reproduction and remediation.
- A statement on the cryptographic constructions and the consensus safety
  argument.
- A retest report after fixes.
- A public summary the maintainers can link from the README.
- Confirmation that no critical or high finding remains open, or a written
  risk acceptance for each remaining item.

## Proposal checklist

- [ ] Firm profile and two relevant Rust/crypto engagements.
- [ ] Named reviewers and their availability.
- [ ] Fixed price and payment schedule.
- [ ] Timeline with a retest window.
- [ ] Disclosure and publication terms.
- [ ] Conflict-of-interest declaration.
- [ ] Acceptance of the fixed revision and evidence package.

## Contact

Open an issue in `SSIT2051/Nocturne` with the label `security-audit` or contact
the maintainer through the repository profile. Do not send secrets or
vulnerability details in a public issue.
