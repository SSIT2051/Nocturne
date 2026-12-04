# Public testnet proof

This is a reproducible public testnet run, not a mainnet deployment. It uses a
release build of the node and three independent validator processes, each with
its own chain file.

## Command

```bash
KEEP_RUNNING=1 \
NOCTURNE_BIN=/tmp/nocturne-node-release \
PUBLIC_SEED_URL=https://work-1-kigioacnyxvvzkoz.prod-runtime.all-hands.dev \
PUBLIC_SECONDARY_URL=https://work-2-kigioacnyxvvzkoz.prod-runtime.all-hands.dev \
./scripts/public-testnet.sh
```

## Observed result, 2026-12-04

```text
signed peer records verified at https://work-1-...: 3
signed peer records verified at https://work-2-...: 3
node1: height=35 finalized=35 peers=2
node2: height=35 finalized=35 peers=2
node3: height=35 finalized=35 peers=2
```

The public endpoints then answered over HTTPS:

```text
GET https://work-1-.../v1/status -> HTTP 200
  height=37 finalized_height=37 validators=3 peers=2
GET https://work-2-.../v1/status -> HTTP 200
  height=37 finalized_height=37 validators=3 peers=2
```

`GET /v1/peers` returned three records. Each record was checked with an
independent Python Ed25519 implementation: the signature verified over the
canonical URL, public key and sequence, and the `noct1` address matched the
public key. The two public nodes learned the third node through the seed.

## Sustained run

The same three processes were still running at 22:07 UTC: both public seeds
reported `height=961 finalized_height=960`, `validators=3`, `peers=2` and three
signed peer records. No restart or manual intervention occurred between the
observations.

## Stall and recovery

At 22:28 UTC the three processes stopped producing at height 1640 while all
three still answered RPC. The proposer loop was waiting on outbound peer calls
that had no deadline; a connection that stopped responding could block it
indefinitely. The fix adds a shared client with a 2s connect timeout and a 5s
request timeout, covered by a stalled-peer test. The nodes were restarted on the
same chain files at 23:01 UTC, resumed from 1640, and reached
`height=1679 finalized_height=1679` two minutes later.

## What this proves

- A release binary can run a multi-validator public testnet.
- Nodes discover each other from one seed and gossip blocks and votes over
  public HTTPS.
- Signed peer records are accepted and cryptographically valid.
- Three validators reach finality.

## What this does not prove

- It is not mainnet: there is no independent audit, no production key custody,
  no long-running public seed fleet and no real economic traffic.
- The endpoints are ephemeral runtime hosts, not permanent infrastructure.
