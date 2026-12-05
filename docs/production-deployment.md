# Production deployment evidence

**Status: public production-candidate deployment, not mainnet.** This document
records a real three-validator deployment on public HTTPS endpoints, the
commands used, the monitoring surface and the sustained soak evidence. It does
not claim a mainnet launch: the mainnet gate in `docs/audit-handoff.md` stays
closed until an independent audit completes.

## Topology

| Role | Endpoint | RPC bind | Notes |
| --- | --- | --- | --- |
| validator 1 + public seed | `https://work-1-kigioacnyxvvzkoz.prod-runtime.all-hands.dev` | `0.0.0.0:12000` | advertises the public URL |
| validator 2 + public seed | `https://work-2-kigioacnyxvvzkoz.prod-runtime.all-hands.dev` | `0.0.0.0:12001` | advertises the public URL |
| validator 3 | `http://127.0.0.1:12002` | `127.0.0.1:12002` | loopback-only voter |

The public endpoints terminate TLS at the runtime proxy and forward `/v1/` to
the node. The node itself binds the RPC port; the proxy is the only public
listener. Validator keys are separate files and are not in the repository.

## Chain parameters

| Field | Value |
| --- | --- |
| chain id | `1313817428` |
| genesis timestamp | `2026-12-04T21:36:03Z` |
| block time | 2 s |
| validators | 3 |
| genesis proposer | `noct1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaamhpx2pq` |
| genesis state root | `b9e16d4c5c6dc8a81b7399b451c0f7f046e2a544a41773e1525deecd6a6fa8e0` |

## Start commands

The deployment uses the release binary built from the audited commit and the
same three-validator genesis on every host:

```bash
nocturne node \
  --data-dir /var/lib/nocturne \
  --key /etc/nocturne/validator.key \
  --rpc 0.0.0.0:12000 \
  --block-time 2 \
  --advertise https://node1.example.net \
  --peer https://node2.example.net \
  --peer http://127.0.0.1:12002
```

Every node advertises a signed `PeerRecord`. A joining node learns the other
members through `/v1/peers` and verifies each record's Ed25519 signature,
address and sequence before merging it. The live deployment was checked with
the independent verifier:

```text
$ ./scripts/verify-peer-records.py \
    https://work-1-... https://work-2-...
https://work-1-...: verified 3 signed peer records
https://work-2-...: verified 3 signed peer records
```

## Finality recovery observed in production

The first soak exposed a real liveness bug. Validator 2 reported
`height=3605 finalized_height=3610`: it had accepted votes for a height it did
not have, then rejected every missing block at or below `finalized_height`.
The node was permanently stranded even though the process answered RPC.

The fix stores future votes until the local block exists, requires the winning
vote hash to match the local block, and lets `apply_block` accept a missing
block between the local head and the finalized height. After restarting the
same data directory on the fixed binary, validator 2 synced 3606 through 3610,
proposed 3611, and reached `height=3615 finalized_height=3614` within ten
seconds. The regression tests are in `crates/nocturne-chain/tests/ledger.rs`.

## Observability

`GET /v1/metrics` exposes Prometheus text gauges:

```text
nocturne_chain_height
nocturne_finalized_height
nocturne_finality_lag_blocks
nocturne_finality_ahead_blocks
nocturne_validators
nocturne_peers
nocturne_mempool_transactions
nocturne_relays
nocturne_channels
nocturne_uptime_seconds
nocturne_build_info
```

The proxy must forward `/v1/metrics` in addition to `/v1/status`. A minimal
scrape check:

```bash
curl -fsS https://node1.example.net/v1/metrics | grep nocturne_chain_height
```

## Soak test

`scripts/soak-testnet.py` samples every public endpoint, writes a CSV and a
JSON summary, and fails if any endpoint stops advancing, loses finality, drops
below three validators, or drops below two peers:

```bash
python3 scripts/soak-testnet.py \
  --url https://node1.example.net \
  --url https://node2.example.net \
  --minutes 30 --interval 15 \
  --out /tmp/nocturne-soak
```

The recorded 30-minute run (2026-12-05) had 120/120 successful samples per
seed, advanced 893 blocks (3755 to 4648), and stayed at finality lag 0 and
finality-ahead 0 with 3 validators and 2 peers. The summary and CSV are in
`docs/evidence/` and `docs/testnet-proof.md`. A passing summary has:

- `blocks_advanced > 0`
- `success_rate >= 0.95`
- `max_finality_lag <= 3`
- `max_finality_ahead <= 1`
- `min_validators >= 3`
- `min_peers >= 2`

## Failure handling

- **No blocks, processes alive:** the node now has a shared HTTP client with a
  2 s connect timeout and 5 s request timeout. A peer that accepts and stops
  responding cannot block the proposer loop. The regression test is
  `http::tests::a_peer_that_never_responds_times_out`.
- **Finality lag grows:** check `/v1/status`, `/v1/peers` and the peer health
  backoff. Restart a stalled peer only after preserving `chain.bin`.
- **Disk failure:** `state.rs` persists through `chain.bin.tmp` and an atomic
  rename. Keep `chain.bin` and the relay WAL on separate persistent volumes.
- **Key compromise:** stop the validator, remove its key, and rotate the
  validator set through a signed transaction. Never run the same key on two
  hosts.

## What is still missing for mainnet

- Independent third-party audit and public report.
- A mainnet genesis ceremony with independent operators, not one maintainer.
- Permanent seed infrastructure with an on-call rotation and a status page.
- Trusted Windows Authenticode, Apple Developer ID notarization and Android
  release-key signatures.
- Physical Android-device validation.
- Legal, economic and jurisdictional review.

This deployment proves the node, consensus, discovery, finality, metrics and
soak harness work on public infrastructure. It does not prove mainnet
readiness.
