# External audit handoff

Nocturne has **not** had an independent third-party security audit. This page is
the handoff package for engaging one. It records the exact revision, scope,
reproduction commands, evidence and deliverables so an auditor can start
without another discovery phase.

## Engagement status

| Item | State |
| --- | --- |
| Scope and threat model | Written: [`external-audit.md`](external-audit.md), [`threat-model.md`](threat-model.md) |
| Self-review | Written: [`audit-report.md`](audit-report.md) |
| Independent audit | **Not performed** |
| Production deployment proof | Operator runbook, signed release artifacts and a recorded three-validator public testnet; no mainnet deployment |
| Mainnet gate | Closed until the independent audit completes |

## Revision under audit

Use the commit that carries the signed release tag. The tag is the immutable
input; do not audit a moving branch.

```bash
git fetch --tags
git checkout v0.1.1-rc3
git rev-parse HEAD
```

Record the commit hash and the `SHA256SUMS` file from the release in the audit
engagement letter.

## Scope

In scope:

- Handshake, framing, replay protection and session binding.
- Receipt and voucher signatures, domain separation, nonce and epoch binding.
- Ledger transitions, staking, unbonding, finality, slashing and supply bounds.
- Relay claims, settlement, the durable WAL and hosted desktop/mobile claims.
- RPC authentication, CORS, rate limits, gossip authentication and peer
  discovery.
- Desktop, Tauri and Android packaging and runtime startup.
- Operator onboarding and deployment guidance.

Out of scope:

- Mainnet economic calibration.
- Legal and regulatory review.
- Third-party hosted infrastructure.
- Physical-device testing on real Android hardware (CI boots an emulator).

The full list is in [`external-audit.md`](external-audit.md).

## Reproduction

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --exclude nocturne-desktop   # 174 tests
cargo audit                                        # no vulnerabilities
./scripts/verify.sh                                # 36 live checks
./scripts/multinode.sh                             # consensus plus discovery
```

CI also builds the Tauri AppImage, smoke-tests it headless, builds the native
Android APK with `arm64-v8a` and `x86_64`, and boots it on an API 30 AOSP x86_64
emulator. The tag build publishes checksums, GitHub build-provenance
attestations and keyless Sigstore bundles.

## Evidence an auditor should receive

- Commit hash and tag.
- The audit evidence bundle produced by `scripts/audit-bundle.sh`, containing
  the tracked source, test and live-check logs, dependency audit output, the
  public testnet run and the signing-blocker report.
- `SHA256SUMS` and the Sigstore bundle for every artifact.
- CI run URL with all jobs green.
- `docs/audit-report.md`, `docs/threat-model.md`, `docs/external-audit.md`.
- The three-process harness output, including the signed-record discovery
  assertion.
- The public testnet output and the independent Ed25519 record verification.
- The Android emulator boot log and the resumed-activity assertion.
- `scripts/physical-android-smoke.sh` output once real hardware is attached.

## Deliverables required from the firm

- Findings with severity, affected commit and reproduction steps.
- A statement on the cryptographic constructions and the consensus safety
  argument.
- A retest report after fixes.
- A public summary that the maintainers can link from the README.

## Request-for-proposal checklist

- [ ] Firm has Rust, applied cryptography and distributed-systems experience.
- [ ] Scope and out-of-scope list agreed in writing.
- [ ] Fixed commit and tag frozen for the engagement.
- [ ] Evidence bundle and CI access provided.
- [ ] Timeline and retest window agreed.
- [ ] Report publication and disclosure terms agreed.
- [ ] Findings triaged into the issue tracker with owners and deadlines.

Until every box is complete and the report is public, the README keeps mainnet
gated.
