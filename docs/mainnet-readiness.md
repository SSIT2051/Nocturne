# Mainnet readiness

**Decision: not mainnet-ready.** The code, deployment and release pipeline are
production candidates. The gate stays closed until every item below is closed
by evidence, not by a plan.

| Gate | Status | Evidence |
| --- | --- | --- |
| Independent third-party audit | Open | RFP ready: [`audit-rfp.md`](audit-rfp.md). No firm engaged, no report. |
| Mainnet genesis ceremony | Open | No independent-operator ceremony. The public run is a three-validator candidate deployment. |
| Public seed fleet | Partial | Two public HTTPS seeds plus one loopback validator, sustained soak. Not a permanent fleet with on-call. |
| Platform-native signing | Partial | Pipeline proven with test identities: [`platform-signing-proof.md`](platform-signing-proof.md). Owner Authenticode, Developer ID and Android release certificates missing. |
| Physical Android device | Open | Workflow ready (`.github/workflows/physical-android.yml`); `adb devices` is empty in this environment. |
| Authenticated peer discovery | Closed | Signed `PeerRecord`s, address binding, sequence replay protection and live verification (`scripts/verify-peer-records.py`). |
| Supply-chain scan | Closed for known issues | `cargo audit` no vulnerabilities; `cargo deny check` advisories/bans/licenses/sources ok. This is tooling, not an audit. |
| Sustained public soak | Closed for the recorded window | `scripts/soak-testnet.py`, 30 minutes, 120/120 samples per seed, 893 blocks, finality lag 0, three validators, two public seeds. Evidence in `docs/evidence/`. |
| Economic and legal review | Open | No mainnet token, market or jurisdictional review. |

## Production candidate evidence

- [`production-deployment.md`](production-deployment.md): topology, chain
  parameters, start commands, metrics, failure handling and the mainnet gap.
- [`testnet-proof.md`](testnet-proof.md): public run, signed peer records,
  stall/recovery and soak.
- [`platform-signing-proof.md`](platform-signing-proof.md): APK v2/v3,
  Authenticode timestamp, macOS signature.
- [`audit-report.md`](audit-report.md): reproducible self-review, including the
  finality-ahead-of-head fix.
- [`audit-handoff.md`](audit-handoff.md): engagement handoff and open blockers.

## What would change the decision

1. A third-party report with no open critical or high findings, or written risk
   acceptance for each remaining item.
2. A mainnet genesis ceremony with independent validators, published genesis
   hash and a key-custody procedure.
3. Permanent seeds with monitoring, an on-call rotation and a status page.
4. Owner-supplied platform certificates and a verified install on Windows,
   macOS and a physical Android device.
5. A longer soak with real tunnel traffic, relay churn and an RPC outage drill.

Until then, the honest description is: a working, hardened prototype with a
public production-candidate deployment and reproducible evidence.
