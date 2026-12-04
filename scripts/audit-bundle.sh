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
  "$ROOT/docs/testnet-proof.md" "$WORK/bundle/"
[ -f /tmp/nocturne-test.log ] && cp /tmp/nocturne-test.log "$WORK/bundle/tests.log"
[ -f /tmp/nocturne-verify.log ] && cp /tmp/nocturne-verify.log "$WORK/bundle/verify.log"
[ -f /tmp/nocturne-public4.log ] && cp /tmp/nocturne-public4.log "$WORK/bundle/public-testnet.log"
for log in /tmp/verify-release-rc3.log /tmp/verify-release-rc5.log /tmp/verify-release-rc6.log; do
  [ -f "$log" ] && cp "$log" "$WORK/bundle/release-verify.log"
done
( cd "$ROOT" && cargo audit ) >"$WORK/bundle/cargo-audit.log" 2>&1 || true
( cd "$ROOT" && ./scripts/check-release-signing.sh ) >"$WORK/bundle/release-signing.log" 2>&1 || true
( cd "$ROOT" && ./scripts/physical-android-smoke.sh ) >"$WORK/bundle/physical-android.log" 2>&1 || true
( cd "$WORK/bundle" && sha256sum * >SHA256SUMS )
tar -czf "$OUT" -C "$WORK" bundle
echo "wrote $OUT"
sha256sum "$OUT"
