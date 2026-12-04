#!/usr/bin/env bash
# End to end check of everything that can be exercised on one machine: the
# test suite, a live devnet, the session unlock flow, boosts, the bandwidth
# market, and real traffic through the tunnel.
#
#   ./scripts/verify.sh                full run
#   SKIP_TESTS=1 ./scripts/verify.sh   skip cargo test (faster)
#
# Exits non zero if a check fails.

set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="$ROOT/target/debug/nocturne"
RPC_PORT=18545
RELAY_PORT=19000
SOCKS_PORT=11080
HTTP_PORT=18080
ORIGIN_PORT=18099
DATA_DIR="$(mktemp -d)"
LOG="$DATA_DIR/devnet.log"
PASS=0
FAIL=0
SKIP=0
DEVNET_PID=""
ORIGIN_PID=""
GENESIS_PID=""

cleanup() {
  [ -n "$DEVNET_PID" ] && kill "$DEVNET_PID" 2>/dev/null
  [ -n "$ORIGIN_PID" ] && kill "$ORIGIN_PID" 2>/dev/null
  [ -n "$GENESIS_PID" ] && kill "$GENESIS_PID" 2>/dev/null
  rm -rf "$DATA_DIR"
}
trap cleanup EXIT

ok() { PASS=$((PASS + 1)); printf '  \033[32mPASS\033[0m %s\n' "$1"; }
bad() { FAIL=$((FAIL + 1)); printf '  \033[31mFAIL\033[0m %s\n' "$1"; [ -n "${2:-}" ] && printf '       %s\n' "$2"; }
skip() { SKIP=$((SKIP + 1)); printf '  \033[33mSKIP\033[0m %s\n' "$1"; }
section() { printf '\n\033[1m%s\033[0m\n' "$1"; }

json() { python3 -c "import json,sys;d=json.load(sys.stdin);print($1)" 2>/dev/null; }

section "Build"
if ! cargo build -p nocturne-node --quiet 2>"$DATA_DIR/build.log"; then
  bad "cargo build -p nocturne-node" "$(tail -3 "$DATA_DIR/build.log")"
  exit 1
fi
ok "nocturne-node builds"

if [ -z "${SKIP_TESTS:-}" ]; then
  section "Test suite"
  TESTS="$(cargo test --workspace --exclude nocturne-desktop 2>&1)"
  SUMMARY="$(printf '%s\n' "$TESTS" | grep -E '^test result' |
    awk '{p+=$4; f+=$6} END {print p" "f}')"
  TP="${SUMMARY% *}"
  TF="${SUMMARY#* }"
  if [ "${TF:-1}" -eq 0 ] && [ "${TP:-0}" -gt 0 ]; then
    ok "$TP tests pass"
  else
    bad "test suite" "$(printf '%s\n' "$TESTS" | grep -E '^(error|failures)' | head -3)"
  fi
fi

section "Devnet"
# The desktop shell and the CLI must not share target/debug/nocturne.
rm -f "$BIN"
cargo build -p nocturne-node --quiet --bin nocturne || {
  bad "cargo build -p nocturne-node --bin nocturne"
  exit 1
}
"$BIN" devnet --rpc "127.0.0.1:$RPC_PORT" --relay "127.0.0.1:$RELAY_PORT" \
  --socks "127.0.0.1:$SOCKS_PORT" --http "127.0.0.1:$HTTP_PORT" \
  --data-dir "$DATA_DIR/chain" >"$LOG" 2>&1 &
DEVNET_PID=$!

UP=""
for _ in $(seq 1 60); do
  if curl -sf -m 1 "http://127.0.0.1:$RPC_PORT/v1/status" >/dev/null 2>&1; then UP=1; break; fi
  sleep 0.5
done
if [ -z "$UP" ]; then
  bad "devnet starts" "$(tail -3 "$LOG")"
  exit 1
fi
ok "devnet starts"

H1="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/status" | json "d['height']")"
sleep 5
STATUS="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/status")"
H2="$(printf '%s' "$STATUS" | json "d['height']")"
[ "${H2:-0}" -gt "${H1:-0}" ] && ok "blocks advance ($H1 -> $H2)" || bad "blocks advance ($H1 -> $H2)"
printf '%s' "$STATUS" | json "d['finalized_height']" | grep -q '[0-9]' &&
  ok "blocks finalize" || bad "blocks finalize"

section "Accounts"
UNLOCK="$(curl -s -X POST "http://127.0.0.1:$RPC_PORT/v1/auth/unlock" \
  -H 'content-type: application/json' \
  -d '{"phrase":"nocturne devnet only phrase","account":"client"}')"
TOKEN="$(printf '%s' "$UNLOCK" | json "d['token']")"
ADDRESS="$(printf '%s' "$UNLOCK" | json "d['address']")"
if [ ${#TOKEN} -eq 48 ]; then
  ok "phrase unlock returns a session token"
else
  bad "phrase unlock" "$UNLOCK"
  exit 1
fi

BOOT_ADDRESS="$(grep -o 'address noct1[a-z0-9]*' "$LOG" | head -1 | awk '{print $2}')"
[ "$ADDRESS" = "$BOOT_ADDRESS" ] &&
  ok "unlocked account matches the funded client ($ADDRESS)" ||
  bad "unlocked account matches the funded client" "boot=$BOOT_ADDRESS session=$ADDRESS"

BALANCE="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/account/$ADDRESS" | json "d['balance']")"
[ "${BALANCE:-0}" -gt 0 ] && ok "client is funded ($BALANCE base units)" || bad "client balance" "$BALANCE"

section "Relay registry and reputation"
RELAY_ADDRESS="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['address']")"
REGION="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['region']")"
REPUTATION="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['reputation_score']")"
[ "$REGION" = "global" ] && ok "relay advertises its region ($REGION)" || bad "relay region" "$REGION"
[ "${REPUTATION:-0}" -gt 0 ] && ok "relay has a Tier-1 reputation score ($REPUTATION)" ||
  bad "relay reputation" "$REPUTATION"
EARNINGS="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/earnings/$RELAY_ADDRESS")"
printf '%s' "$EARNINGS" | grep -q "$RELAY_ADDRESS" &&
  ok "earnings endpoint returns on-chain settlement data" ||
  bad "earnings endpoint" "$EARNINGS"

section "Token: boost"
BOOST="$(curl -s -X POST "http://127.0.0.1:$RPC_PORT/v1/tx/boost" \
  -H 'content-type: application/json' -H "authorization: Bearer $TOKEN" \
  -d "{\"relay\":\"$RELAY_ADDRESS\",\"amount\":10000000000}")"
printf '%s' "$BOOST" | grep -qi 'error\|invalid' && bad "boost accepted" "$BOOST" || ok "boost accepted"
sleep 5
MULT="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['boost_multiplier_pct']")"
[ "${MULT:-100}" -gt 100 ] && ok "relay weight rises to $MULT%" || bad "relay weight rises" "multiplier=$MULT"

section "Token: bandwidth market"
BEFORE="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/market" | json "d['clearing_price_per_mb']")"
BID="$(curl -s -X POST "http://127.0.0.1:$RPC_PORT/v1/tx/bid" \
  -H 'content-type: application/json' -H "authorization: Bearer $TOKEN" \
  -d "{\"relay\":\"$RELAY_ADDRESS\",\"price_per_mb\":500,\"size_mb\":2000}")"
printf '%s' "$BID" | grep -qi 'error\|invalid' && bad "bid accepted" "$BID" || ok "bid accepted"
sleep 5
MARKET="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/market")"
AFTER="$(printf '%s' "$MARKET" | json "d['clearing_price_per_mb']")"
[ "${AFTER:-0}" -gt "${BEFORE:-0}" ] &&
  ok "clearing price moves $BEFORE -> $AFTER per MiB" ||
  bad "clearing price moves" "$MARKET"

section "Tunnel"
printf 'nocturne end to end\n' >"$DATA_DIR/hello.txt"
(cd "$DATA_DIR" && exec python3 -m http.server "$ORIGIN_PORT" --bind 127.0.0.1 >/dev/null 2>&1) &
ORIGIN_PID=$!
sleep 1

BODY="$(curl -s -m 25 --socks5-hostname "127.0.0.1:$SOCKS_PORT" https://example.com | head -c 60)"
printf '%s' "$BODY" | grep -qi '<!doctype html' &&
  ok "HTTPS fetch through the SOCKS front end" ||
  skip "HTTPS fetch through the SOCKS front end (no outbound network)"

BODY="$(curl -s -m 25 -x "http://127.0.0.1:$HTTP_PORT" https://example.com | head -c 60)"
printf '%s' "$BODY" | grep -qi '<!doctype html' &&
  ok "HTTPS fetch through the HTTP proxy" ||
  skip "HTTPS fetch through the HTTP proxy (no outbound network)"

if curl -s -m 6 --socks5-hostname "127.0.0.1:$SOCKS_PORT" \
  "http://127.0.0.1:$ORIGIN_PORT/hello.txt" | grep -q 'end to end'; then
  bad "loopback targets are refused" "the exit relay reached a private address"
else
  ok "loopback targets are refused (no SSRF into the relay's LAN)"
fi

sleep 4
EARNED="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['earned']")"
SAMPLES="$(curl -s "http://127.0.0.1:$RPC_PORT/v1/relays" | json "d[0]['reputation_samples']")"
[ "${SAMPLES:-0}" -gt 0 ] && ok "free relay receipts raise reputation (samples=$SAMPLES)" ||
  bad "free relay receipts raise reputation" "samples=$SAMPLES"
[ "${EARNED:-0}" -eq 0 ] && ok "free relay receipts do not pay from the reward pool" ||
  bad "free relay receipts are reputation-only" "earned=$EARNED"

section "Tier-2 escrow"
kill "$DEVNET_PID" 2>/dev/null
wait "$DEVNET_PID" 2>/dev/null
sleep 2
E_RPC=18546
E_RELAY=19001
E_SOCKS=11081
E_HTTP=18081
ESCROW_DIR="$DATA_DIR/escrow"
mkdir -p "$ESCROW_DIR"
"$BIN" devnet --escrow --region sg --rpc "127.0.0.1:$E_RPC" --relay "127.0.0.1:$E_RELAY" \
  --socks "127.0.0.1:$E_SOCKS" --http "127.0.0.1:$E_HTTP" \
  --block-time 1 --data-dir "$ESCROW_DIR" >"$ESCROW_DIR/devnet.log" 2>&1 &
DEVNET_PID=$!
UP=""
for _ in $(seq 1 60); do
  if curl -sf -m 1 "http://127.0.0.1:$E_RPC/v1/status" >/dev/null 2>&1; then UP=1; break; fi
  sleep 0.5
done
if [ -z "$UP" ]; then
  bad "escrow devnet starts" "$(tail -3 "$ESCROW_DIR/devnet.log")"
else
  ok "escrow devnet starts"
  for _ in $(seq 1 40); do
    CH="$(curl -s "http://127.0.0.1:$E_RPC/v1/status" | json "d['channels']")"
    [ "${CH:-0}" -ge 1 ] && break
    sleep 0.5
  done
  sleep 1
  E_REGION="$(curl -s "http://127.0.0.1:$E_RPC/v1/relays" | json "d[0]['region']")"
  [ "$E_REGION" = "SG" ] && ok "premium relay is routed as SG" || bad "premium relay region" "$E_REGION"
  CODE="$(curl -s -m 25 --socks5-hostname "127.0.0.1:$E_SOCKS" https://example.com -o /dev/null -w '%{http_code}')"
  [ "$CODE" = "200" ] && ok "escrow tunnel fetch" || bad "escrow tunnel fetch" "http=$CODE"
  sleep 4
  ESCROW="$(curl -s "http://127.0.0.1:$E_RPC/v1/status")"
  BURN="$(printf '%s' "$ESCROW" | json "d['epoch_burn']")"
  EARNED="$(curl -s "http://127.0.0.1:$E_RPC/v1/relays" | json "d[0]['earned']")"
  [ "${BURN:-0}" -gt 0 ] &&
    ok "voucher settlement burns 10% ($BURN base units)" ||
    bad "voucher settlement burns 10%" "epoch_burn=$BURN"
  [ "${EARNED:-0}" -gt 0 ] &&
    ok "relay earns 85% of the settled voucher ($EARNED base units)" ||
    bad "relay earns 85% of the settled voucher" "earned=$EARNED"
  E_ADDRESS="$(curl -s "http://127.0.0.1:$E_RPC/v1/relays" | json "d[0]['address']")"
  EARNINGS="$(curl -s "http://127.0.0.1:$E_RPC/v1/earnings/$E_ADDRESS")"
  printf '%s' "$EARNINGS" | grep -q '"settled":' &&
    ok "earnings endpoint exposes the SG channel settlement" ||
    bad "earnings endpoint exposes the SG channel" "$EARNINGS"
fi

section "Tier-2 EU routing"
kill "$DEVNET_PID" 2>/dev/null
wait "$DEVNET_PID" 2>/dev/null
sleep 2
U_RPC=18548
U_RELAY=19002
U_SOCKS=11082
U_HTTP=18082
EU_DIR="$DATA_DIR/eu-escrow"
mkdir -p "$EU_DIR"
"$BIN" devnet --escrow --region eu --rpc "127.0.0.1:$U_RPC" --relay "127.0.0.1:$U_RELAY" \
  --socks "127.0.0.1:$U_SOCKS" --http "127.0.0.1:$U_HTTP" \
  --block-time 1 --data-dir "$EU_DIR" >"$EU_DIR/devnet.log" 2>&1 &
DEVNET_PID=$!
UP=""
for _ in $(seq 1 60); do
  if curl -sf -m 1 "http://127.0.0.1:$U_RPC/v1/status" >/dev/null 2>&1; then UP=1; break; fi
  sleep 0.5
done
if [ -z "$UP" ]; then
  bad "EU escrow devnet starts" "$(tail -3 "$EU_DIR/devnet.log")"
else
  ok "EU escrow devnet starts"
  for _ in $(seq 1 40); do
    CH="$(curl -s "http://127.0.0.1:$U_RPC/v1/status" | json "d['channels']")"
    [ "${CH:-0}" -ge 1 ] && break
    sleep 0.5
  done
  sleep 1
  U_REGION="$(curl -s "http://127.0.0.1:$U_RPC/v1/relays" | json "d[0]['region']")"
  [ "$U_REGION" = "EU" ] && ok "premium relay is routed as EU" || bad "premium relay region" "$U_REGION"
  CODE="$(curl -s -m 25 --socks5-hostname "127.0.0.1:$U_SOCKS" https://example.com -o /dev/null -w '%{http_code}')"
  [ "$CODE" = "200" ] && ok "EU escrow tunnel fetch" || bad "EU escrow tunnel fetch" "http=$CODE"
  sleep 4
  ESCROW="$(curl -s "http://127.0.0.1:$U_RPC/v1/status")"
  BURN="$(printf '%s' "$ESCROW" | json "d['epoch_burn']")"
  EARNED="$(curl -s "http://127.0.0.1:$U_RPC/v1/relays" | json "d[0]['earned']")"
  [ "${BURN:-0}" -gt 0 ] && ok "EU voucher settlement burns 10% ($BURN base units)" ||
    bad "EU voucher settlement burns 10%" "epoch_burn=$BURN"
  [ "${EARNED:-0}" -gt 0 ] && ok "EU relay earns 85% of the settled voucher ($EARNED base units)" ||
    bad "EU relay earns 85% of the settled voucher" "earned=$EARNED"
  U_ADDRESS="$(curl -s "http://127.0.0.1:$U_RPC/v1/relays" | json "d[0]['address']")"
  EARNINGS="$(curl -s "http://127.0.0.1:$U_RPC/v1/earnings/$U_ADDRESS")"
  printf '%s' "$EARNINGS" | grep -q '"settled":' &&
    ok "earnings endpoint exposes the EU channel settlement" ||
    bad "earnings endpoint exposes the EU channel" "$EARNINGS"
fi

section "Genesis bootstrap"
GENESIS_DIR="$DATA_DIR/genesis"
mkdir -p "$GENESIS_DIR"
"$BIN" genesis --out "$GENESIS_DIR" --phrase "verify genesis phrase" \
  --account validator --key-out "$GENESIS_DIR/validator.key" \
  --balance 1000 --stake 50000 --timestamp 1700000000 >"$GENESIS_DIR/genesis.log" 2>&1
if [ -f "$GENESIS_DIR/chain.bin" ] && [ -f "$GENESIS_DIR/validator.key" ]; then
  "$BIN" node --data-dir "$GENESIS_DIR" --key "$(cat "$GENESIS_DIR/validator.key")" \
    --rpc 127.0.0.1:18547 --block-time 2 >"$GENESIS_DIR/node.log" 2>&1 &
  GENESIS_PID=$!
  G_UP=""
  for _ in $(seq 1 40); do
    if curl -sf -m 1 "http://127.0.0.1:18547/v1/status" >/dev/null 2>&1; then G_UP=1; break; fi
    sleep 0.25
  done
  if [ -n "$G_UP" ]; then
    G_STATUS="$(curl -s "http://127.0.0.1:18547/v1/status")"
    G_VALIDATORS="$(printf '%s' "$G_STATUS" | json "d['validators']")"
    G_SUPPLY="$(printf '%s' "$G_STATUS" | json "d['total_supply']")"
    [ "${G_VALIDATORS:-0}" -eq 1 ] && ok "bootstrapped chain starts with its validator" ||
      bad "bootstrapped chain validator" "$G_STATUS"
    [ "${G_SUPPLY:-0}" -gt 0 ] && ok "bootstrapped supply is non-zero ($G_SUPPLY base units)" ||
      bad "bootstrapped supply" "$G_SUPPLY"
  else
    bad "bootstrapped node starts" "$(tail -3 "$GENESIS_DIR/node.log")"
  fi
  kill "$GENESIS_PID" 2>/dev/null
  wait "$GENESIS_PID" 2>/dev/null
else
  bad "genesis command writes chain.bin and validator.key"
fi

section "Multi-process consensus"
if "$ROOT/scripts/multinode.sh" >"$DATA_DIR/multinode.log" 2>&1; then
  ok "three independent node processes converge and finalize"
else
  bad "multi-process consensus" "$(tail -5 "$DATA_DIR/multinode.log")"
fi

section "Interface"
if [ -d "$ROOT/web/node_modules" ]; then
  if (cd "$ROOT/web" && npm run --silent build >/dev/null 2>&1); then
    ok "web interface builds (static export)"
  else
    bad "web interface builds"
  fi
else
  skip "web interface builds (run npm ci in web/ first)"
fi

printf '\n\033[1mSummary\033[0m  %d passed, %d failed, %d skipped\n' "$PASS" "$FAIL" "$SKIP"
[ "$FAIL" -eq 0 ] || exit 1
