#!/usr/bin/env bash
# Start a three-validator public testnet, verify signed peer discovery and
# finality, and either leave it running or clean up.
#
# PUBLIC_SEED_URL / PUBLIC_SECONDARY_URL select the advertised HTTPS URLs.
# KEEP_RUNNING=1 leaves the processes and data directory in place.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK="${NOCTURNE_TESTNET_DIR:-$(mktemp -d)}"
BASE="${NOCTURNE_TESTNET_BASE:-12000}"
SEED_URL="${PUBLIC_SEED_URL:-http://127.0.0.1:$BASE}"
SECONDARY_URL="${PUBLIC_SECONDARY_URL:-http://127.0.0.1:$((BASE + 1))}"
THIRD_URL="${PUBLIC_THIRD_URL:-http://127.0.0.1:$((BASE + 2))}"
KEEP="${KEEP_RUNNING:-0}"
PIDS=()

cleanup() {
  if [ "$KEEP" = "1" ]; then
    echo "testnet left running in $WORK"
    return
  fi
  for pid in "${PIDS[@]:-}"; do kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

BIN="${NOCTURNE_BIN:-$ROOT/target/debug/nocturne}"
if [ ! -x "$BIN" ] || ! "$BIN" --help 2>&1 | grep -q "genesis"; then
  (cd "$ROOT" && cargo build -p nocturne-node --bin nocturne >/dev/null)
  cp "$ROOT/target/debug/nocturne" "$WORK/nocturne"
  BIN="$WORK/nocturne"
fi

mkdir -p "$WORK/genesis" "$WORK/keys"
"$BIN" genesis --out "$WORK/genesis" --validators 3 --key-dir "$WORK/keys" \
  --phrase "nocturne public testnet" >"$WORK/genesis.log" 2>&1
for i in 1 2 3; do
  mkdir -p "$WORK/node$i"
  cp "$WORK/genesis/chain.bin" "$WORK/node$i/chain.bin"
done

start_node() {
  local i="$1" bind="$2" advertise="$3"
  shift 3
  nohup "$BIN" node --data-dir "$WORK/node$i" \
    --key "$(cat "$WORK/keys/validator-$i.key")" --rpc "$bind" \
    --block-time 2 --advertise "$advertise" "$@" \
    >"$WORK/node$i.log" 2>&1 &
  PIDS+=("$!")
}

BIND1="127.0.0.1:$BASE"
BIND2="127.0.0.1:$((BASE + 1))"
case "$SEED_URL" in
  http://127.0.0.1*|http://localhost*) ;;
  *) BIND1="0.0.0.0:$BASE" ;;
esac
case "$SECONDARY_URL" in
  http://127.0.0.1*|http://localhost*) ;;
  *) BIND2="0.0.0.0:$((BASE + 1))" ;;
esac

start_node 1 "$BIND1" "$SEED_URL" --peer "$SECONDARY_URL" --peer "$THIRD_URL"
start_node 2 "$BIND2" "$SECONDARY_URL" --peer "$SEED_URL"
start_node 3 "127.0.0.1:$((BASE + 2))" "$THIRD_URL" --peer "$SEED_URL"

for _ in $(seq 1 60); do
  ok=1
  for i in 1 2 3; do
    curl -sf -m 2 "http://127.0.0.1:$((BASE + i))/v1/status" >/dev/null || ok=0
  done
  [ "$ok" = 1 ] && break
  sleep 1
done

sleep 8
python3 - "$SEED_URL" "$SECONDARY_URL" "$BASE" <<'PY'
import base64, json, struct, sys, urllib.request
from blake3 import blake3
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

def get(url):
    with urllib.request.urlopen(url, timeout=10) as response:
        return json.load(response)

def hd(domain, data):
    h = blake3()
    h.update(struct.pack('<Q', len(domain))); h.update(domain.encode())
    h.update(struct.pack('<Q', len(data))); h.update(data)
    return h.digest()

def address(pk):
    payload = hd('nocturne/address', pk)[:20]
    checksum = hd('nocturne/address-checksum', payload)[:4]
    return 'noct1' + base64.b32encode(payload + checksum).decode().lower().rstrip('=')

for base in sys.argv[1:3]:
    body = get(base.rstrip('/') + '/v1/peers')
    assert len(body['records']) == 3, body
    for record in body['records']:
        pk = bytes.fromhex(record['public_key'])
        url, seq = record['url'], record['sequence']
        message = b'nocturne/peer-record/v1' + struct.pack('>I', len(url)) + url.encode() + pk + struct.pack('>Q', seq)
        Ed25519PublicKey.from_public_bytes(pk).verify(bytes.fromhex(record['signature']), message)
        assert address(pk) == record['address']
    print(f"signed peer records verified at {base}: {len(body['records'])}")

for i in (1, 2, 3):
    status = get(f'http://127.0.0.1:{int(sys.argv[3]) + i - 1}/v1/status')
    assert status['validators'] == 3, status
    assert status['height'] > 3, status
    assert status['finalized_height'] > 0, status
    print(f"node{i}: height={status['height']} finalized={status['finalized_height']} peers={status['peers']}")
PY
