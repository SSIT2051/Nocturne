#!/usr/bin/env bash
# Reproducible supply-chain and unsafe-code scan. This is independent tooling,
# not a substitute for a human third-party audit.
set -euo pipefail
OUT="${1:-/tmp/nocturne-security}"
mkdir -p "$OUT"

{
  echo "== cargo audit =="
  cargo audit
  echo
  echo "== cargo deny =="
  cargo deny check
  echo
  echo "== duplicate dependency versions =="
  cargo tree --workspace --duplicates
  echo
  echo "== unsafe blocks =="
  grep -RIn --include='*.rs' '\bunsafe\b' crates apps 2>/dev/null || true
  echo
  echo "== workspace packages =="
  cargo metadata --format-version 1 --no-deps \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); print("\n".join(sorted(p["name"]+" "+p["version"] for p in d["packages"])))'
} > "$OUT/security-scan.txt" 2>&1

echo "wrote $OUT/security-scan.txt"
