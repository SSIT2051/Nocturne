#!/usr/bin/env bash
# Build an audit evidence bundle for an external firm.
#
# The bundle contains the tracked source tree, the commit hash, test and live
# verification logs, dependency-audit output and the public testnet evidence.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REV="$(git -C "$ROOT" rev-parse --short HEAD)"
OUT="${1:-/tmp/nocturne-audit-$REV.tar.gz}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$WORK/bundle"
git -C "$ROOT" ls-files -z | tar --null -C "$ROOT" -cf "$WORK/source.tar" -T -
{
  echo "commit=$REV"
  echo "commit_full=$(git -C "$ROOT" rev-parse HEAD)"
  echo "branch=$(git -C "$ROOT" rev-parse --abbrev-ref HEAD)"
  echo "generated=$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "rust=$(rustc --version)"
  echo "cargo=$(cargo --version)"
} >"$WORK/bundle/MANIFEST.txt"
mv "$WORK/source.tar" "$WORK/bundle/source.tar"
cp "$ROOT/docs/audit-report.md" "$ROOT/docs/external-audit.md" \
  "$ROOT/docs/audit-handoff.md" "$ROOT/docs/threat-model.md" \
  "$ROOT/docs/testnet-proof.md" "$ROOT/docs/production-deployment.md" \
  "$ROOT/docs/platform-signing-proof.md" "$ROOT/docs/audit-rfp.md" \
  "$ROOT/docs/mainnet-readiness.md" "$ROOT/docs/operators.md" "$WORK/bundle/"
mkdir -p "$WORK/bundle/evidence"
cp "$ROOT"/docs/evidence/* "$WORK/bundle/evidence/"
[ -f /tmp/nocturne-test.log ] && cp /tmp/nocturne-test.log "$WORK/bundle/tests.log"
[ -f /tmp/nocturne-verify.log ] && cp /tmp/nocturne-verify.log "$WORK/bundle/verify.log"
[ -f /tmp/nocturne-clippy.log ] && cp /tmp/nocturne-clippy.log "$WORK/bundle/clippy.log"
[ -f /tmp/nocturne-public4.log ] && cp /tmp/nocturne-public4.log "$WORK/bundle/public-testnet.log"
[ -f /tmp/public-endpoints.log ] && cp /tmp/public-endpoints.log "$WORK/bundle/public-endpoints.log"
[ -f /tmp/peer-records.log ] && cp /tmp/peer-records.log "$WORK/bundle/peer-records.log"
for log in /tmp/verify-release-rc3.log /tmp/verify-release-rc5.log /tmp/verify-release-rc6.log; do
  [ -f "$log" ] && cp "$log" "$WORK/bundle/release-verify.log"
done
( cd "$ROOT" && cargo audit ) >"$WORK/bundle/cargo-audit.log" 2>&1 || true
( cd "$ROOT" && ./scripts/security-scan.sh "$WORK/security" ) >"$WORK/bundle/security-scan.log" 2>&1 || true
[ -f /tmp/nocturne-soak/summary.json ] && cp /tmp/nocturne-soak/summary.json "$WORK/bundle/soak-summary.json"
[ -f /tmp/nocturne-soak/samples.csv ] && cp /tmp/nocturne-soak/samples.csv "$WORK/bundle/soak-samples.csv"
[ -f /tmp/nocturne-platform-signed/SIGNING-REPORT.md ] && cp /tmp/nocturne-platform-signed/SIGNING-REPORT.md "$WORK/bundle/SIGNING-REPORT.md"
( cd "$ROOT" && ./scripts/check-release-signing.sh ) >"$WORK/bundle/release-signing.log" 2>&1 || true
( cd "$ROOT" && ./scripts/physical-android-smoke.sh ) >"$WORK/bundle/physical-android.log" 2>&1 || true
( cd "$WORK/bundle" && find . -maxdepth 2 -type f ! -name SHA256SUMS -print0 \
    | sort -z | xargs -0 sha256sum >SHA256SUMS )
tar -czf "$OUT" -C "$WORK" bundle
echo "wrote $OUT"
sha256sum "$OUT"
