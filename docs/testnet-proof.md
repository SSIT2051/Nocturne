# Public testnet proof

This is a reproducible public testnet run, not a mainnet deployment. It uses a
release build of the node and three independent validator processes, each with
its own chain file. The recorded binary is 6.2 MiB with SHA-256
`25276691c8155e807da3ab8b9e4465e3ff15da5df37dc27dc7d70ec13f310c0d`.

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

The endpoint matrix was rechecked against the final binary:

```text
/health       200
/v1/status    200
/v1/metrics   200
/v1/peers     200
/v1/blocks/0  200
/metrics      404 through the public proxy (the node route is not exposed)
```

`GET /v1/peers` returned three records. Each record was checked with an
independent Python Ed25519 implementation: the signature verified over the
canonical URL, public key and sequence, and the `noct1` address matched the
public key. The two public nodes learned the third node through the seed.

The live check is reproducible without reading node internals:

```text
$ ./scripts/verify-peer-records.py \
    https://work-1-... https://work-2-...
https://work-1-...: verified 3 signed peer records
https://work-2-...: verified 3 signed peer records
```

Raw output: [`evidence/peer-records.txt`](evidence/peer-records.txt).

## Sustained run

The same three processes were still running at 22:07 UTC: both public seeds
reported `height=961 finalized_height=960`, `validators=3`, `peers=2` and three
signed peer records. No restart or manual intervention occurred between the
observations.

## 30-minute soak, final binary

The final binary (with the finality fix and the ahead gauge) ran from 00:02:20
to 00:32:20 UTC on 2026-12-05. Both public seeds returned 120 of 120 samples:

```text
height 3755 -> 4648 (+893 blocks)
success_rate 1.0
max_finality_lag 0
max_finality_ahead 0
min_validators 3
min_peers 2
```

The machine-readable summary and every sample are in
[`evidence/soak-summary.json`](evidence/soak-summary.json) and
[`evidence/soak-samples.csv`](evidence/soak-samples.csv).

## Stall and recovery

At 22:28 UTC the three processes stopped producing at height 1640 while all
three still answered RPC. The proposer loop was waiting on outbound peer calls
that had no deadline; a connection that stopped responding could block it
indefinitely. The fix adds a shared client with a 2s connect timeout and a 5s
request timeout, covered by a stalled-peer test. The nodes were restarted on the
same chain files at 23:01 UTC, resumed from 1640, and reached
`height=1679 finalized_height=1679` two minutes later.

## Finality ahead of head

The first soak caught a liveness bug that the unit tests had missed. Validator
2 reported `height=3605 finalized_height=3610` and stopped advancing. It had
accepted two-thirds votes for a height it did not have, then rejected the
missing blocks as `Finalized` because they were at or below the finalized
height. The process stayed alive and answered RPC, so a process check alone
would not have caught it.

The fix stores future votes until the local block exists, requires the winning
hash to match the local block, and lets a node apply missing blocks between its
head and the finalized height. On restart with the fixed binary and the same
data directory, validator 2 synced 3606 through 3610, proposed 3611 and reached
`height=3615 finalized_height=3614` in ten seconds. `nocturne_finality_ahead_blocks`
is now exported so the condition is visible to monitoring. Raw excerpt:
[`evidence/finality-recovery.txt`](evidence/finality-recovery.txt).

## What this proves

- A release binary can run a multi-validator public testnet.
- Nodes discover each other from one seed and gossip blocks and votes over
  public HTTPS.
- Signed peer records are accepted and cryptographically valid.
- Three validators reach finality.
- The final binary sustained 30 minutes of public sampling with zero failed
  samples, zero finality lag and zero finality-ahead blocks.

## What this does not prove

- It is not mainnet: there is no independent audit, no production key custody,
  no long-running public seed fleet and no real economic traffic.
- The endpoints are ephemeral runtime hosts, not permanent infrastructure.
