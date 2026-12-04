#!/usr/bin/env bash
# Prove that three independent node processes, each with its own chain file,
# agree on blocks and finality over the peer gossip links.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${NOCTURNE_BIN:-$ROOT/target/debug/nocturne}"
BASE="${NOCTURNE_MULTINODE_BASE:-18600}"
WORK="$(mktemp -d)"
PIDS=()
FAILED=0

cleanup() {
  for pid in "${PIDS[@]:-}"; do
    kill "$pid" 2>/dev/null || true
  done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

pass() { printf '  PASS %s\n' "$1"; }
fail() { printf '  FAIL %s\n' "$1"; FAILED=1; }

if [ ! -x "$BIN" ]; then
  echo "build nocturne-node first: cargo build -p nocturne-node" >&2
  exit 2
fi

if ! "$BIN" genesis --out "$WORK/genesis" --validators 3 --key-dir "$WORK/keys" \
  --phrase "nocturne multinode test phrase" >"$WORK/genesis.log" 2>&1; then
  echo "genesis failed" >&2
  cat "$WORK/genesis.log" >&2
  exit 2
fi
for i in 1 2 3; do
  mkdir -p "$WORK/node$i"
  cp "$WORK/genesis/chain.bin" "$WORK/node$i/chain.bin"
done

for i in 1 2 3; do
  key="$(cat "$WORK/keys/validator-$i.key")"
  peers=()
  for j in 1 2 3; do
    if [ "$j" != "$i" ]; then
      peers+=(--peer "http://127.0.0.1:$((BASE + j))")
    fi
  done
  "$BIN" node --data-dir "$WORK/node$i" --key "$key" \
    --rpc "127.0.0.1:$((BASE + i))" --block-time 2 "${peers[@]}" \
    >"$WORK/node$i.log" 2>&1 &
  PIDS+=("$!")
done

status() {
  curl -sf "http://127.0.0.1:$((BASE + $1))/v1/status"
}

for _ in $(seq 1 40); do
  ok=1
  for i in 1 2 3; do status "$i" >/dev/null 2>&1 || ok=0; done
  [ "$ok" = 1 ] && break
  sleep 0.5
done

sleep 8
HEIGHTS=()
FINALIZED=()
for i in 1 2 3; do
  json="$(status "$i" 2>/dev/null || true)"
  height="$(printf '%s' "$json" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("height",0))' 2>/dev/null || echo 0)"
  final="$(printf '%s' "$json" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("finalized_height",0))' 2>/dev/null || echo 0)"
  validators="$(printf '%s' "$json" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("validators",0))' 2>/dev/null || echo 0)"
  HEIGHTS+=("$height")
  FINALIZED+=("$final")
  if [ "$validators" -eq 3 ]; then
    pass "node$i sees 3 validators"
  else
    fail "node$i sees $validators validators"
  fi
done

if [ "${HEIGHTS[0]}" -gt 3 ] && [ "${HEIGHTS[1]}" -gt 3 ] && [ "${HEIGHTS[2]}" -gt 3 ]; then
  pass "all three processes advanced past height 3 (${HEIGHTS[*]})"
else
  fail "heights did not advance (${HEIGHTS[*]})"
fi

if [ "${FINALIZED[0]}" -gt 0 ] && [ "${FINALIZED[1]}" -gt 0 ] && [ "${FINALIZED[2]}" -gt 0 ]; then
  pass "all three processes finalized a block (${FINALIZED[*]})"
else
  fail "no finality (${FINALIZED[*]})"
fi

spread=$(( ${HEIGHTS[0]} > ${HEIGHTS[1]} ? ${HEIGHTS[0]} - ${HEIGHTS[1]} : ${HEIGHTS[1]} - ${HEIGHTS[0]} ))
spread2=$(( ${HEIGHTS[0]} > ${HEIGHTS[2]} ? ${HEIGHTS[0]} - ${HEIGHTS[2]} : ${HEIGHTS[2]} - ${HEIGHTS[0]} ))
if [ "$spread" -le 2 ] && [ "$spread2" -le 2 ]; then
  pass "heights converge (spread <= 2)"
else
  fail "heights diverge (${HEIGHTS[*]})"
fi

if [ "$FAILED" -ne 0 ]; then
  for i in 1 2 3; do echo "--- node$i.log ---"; tail -20 "$WORK/node$i.log"; done
  exit 1
fi
printf 'Summary  multi-process consensus passed\n'
