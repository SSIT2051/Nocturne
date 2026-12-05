# Running a Nocturne node

This is the operator onboarding path for a public or private Nocturne network.
It assumes a Linux host with a release binary and a chain file produced by a
genesis ceremony.

## 1. Build

```bash
cargo build --release -p nocturne-node
install -m 0755 target/release/nocturne /usr/local/bin/nocturne
```

The binary is self-contained. The desktop, relay and validation-server paths
are separate commands in the same binary.

## 2. Genesis ceremony

One operator creates the chain once:

```bash
nocturne genesis \
  --out ./data/genesis \
  --phrase "$NOCTURNE_PHRASE" \
  --validators 3 \
  --key-dir ./data/keys \
  --balance 1000 \
  --stake 50000
```

This writes `chain.bin` and `validator-1.key` ... `validator-N.key`. Distribute
`chain.bin` to every node and give each validator only its own key. Never copy
one validator key to two hosts: equivocation is slashable.

For a single-validator network, omit `--validators` and use `--key-out`.

## 3. Verify a release

```bash
./scripts/verify-release.sh v0.1.1-rc6
```

The script downloads the tag assets, checks `SHA256SUMS` and verifies every
keyless Sigstore bundle against the GitHub Actions OIDC issuer. Verify the tag
before installing a release binary.

## 4. Start a node

```bash
nocturne node \
  --data-dir /var/lib/nocturne \
  --key "$(cat /etc/nocturne/validator.key)" \
  --rpc 0.0.0.0:8545 \
  --advertise https://node1.example.net \
  --peer https://seed.example.net \
  --rpc-token "$NOCTURNE_RPC_TOKEN"
```

- `--advertise` is the public RPC URL other nodes should use for this node. It
  is returned by `/v1/peers`; without it a seed can still serve its known peers,
  but it cannot introduce itself.
- `--peer` is a bootstrap list. One reachable seed is enough. The node calls
  `/v1/peers` every three seconds and merges new URLs into its peer book.
- `--rpc-token` is required for mutating RPC routes. Gossip routes remain
  self-authenticating so peers do not need the token.

## 5. Firewall and TLS

Expose only the RPC port to other nodes and clients. Put it behind a TLS
reverse proxy if it is on the public internet; `--advertise` should then be the
`https://` URL. Do not expose the validator key file or the data directory.

A minimal reverse-proxy target is `127.0.0.1:8545`, with the proxy forwarding
`/v1/` and `/health`. Keep the node's own bind on loopback when a proxy is in
front of it.

## 6. Health and discovery

```bash
curl -fsS https://node1.example.net/health
curl -fsS https://node1.example.net/v1/status | jq '{height,finalized_height,validators,peers}'
curl -fsS https://node1.example.net/v1/metrics | grep nocturne_
curl -fsS https://node1.example.net/v1/peers | jq
```

`/v1/status` reports height, finality, validator count and peer count.
`/v1/metrics` exposes Prometheus gauges for height, finality lag, validators,
peers, mempool, relays, channels and uptime. Forward `/v1/metrics` through the
TLS proxy if a scraper is outside the host.
`/v1/peers` returns the node's known peers plus its advertised URL. The
`records` array contains signed `PeerRecord`s; `peers` is the legacy URL list.
A new node seeded with one member should appear in that member's peer list
within a few seconds and should learn the rest of the network from it.

## 7. Register a relay

A relay needs stake and a public endpoint:

```bash
nocturne wallet register-relay \
  --rpc https://node1.example.net \
  --key "$(cat /etc/nocturne/relay.key)" \
  --endpoint relay1.example.net:9000 \
  --price-per-mb 1000 \
  --capacity-mbps 100 \
  --region eu
```

Run the relay with the same key and a durable data directory:

```bash
nocturne relay \
  --listen 0.0.0.0:9000 \
  --key "$(cat /etc/nocturne/relay.key)" \
  --rpc https://node1.example.net \
  --data-dir /var/lib/nocturne-relay \
  --region eu
```

The relay writes claims and settlements to `nocturne-wal` before submission and
retries after an RPC outage.

## 8. systemd

```ini
[Unit]
Description=Nocturne node
After=network-online.target
Wants=network-online.target

[Service]
User=nocturne
Group=nocturne
EnvironmentFile=/etc/nocturne/node.env
ExecStart=/usr/local/bin/nocturne node \
  --data-dir /var/lib/nocturne \
  --key /etc/nocturne/validator.key \
  --rpc 127.0.0.1:8545 \
  --advertise https://node1.example.net \
  --peer https://seed.example.net
Restart=on-failure
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=/var/lib/nocturne

[Install]
WantedBy=multi-user.target
```

Keep `NOCTURNE_RPC_TOKEN` in `/etc/nocturne/node.env` with mode `0600`.

## 9. Upgrades

1. Stop the service.
2. Back up `chain.bin` and the relay WAL directory.
3. Replace the binary.
4. Start the service and check `/health`, `/v1/status` and `/v1/peers`.
5. Confirm the height advances and finality is non-zero before re-enabling
   traffic.

## 10. Public testnet

`scripts/public-testnet.sh` starts three independent validators, verifies the
signed peer records and checks finality. Use it to rehearse a public seed:

```bash
KEEP_RUNNING=1 \
PUBLIC_SEED_URL=https://seed1.example.net \
PUBLIC_SECONDARY_URL=https://seed2.example.net \
./scripts/public-testnet.sh
```

It builds the node if needed, creates a fresh three-validator genesis, starts
the nodes on ports 12000-12002 and prints heights and finality. With
`KEEP_RUNNING=1` it leaves the data directory and processes in place; the
script prints the path. This is a testnet rehearsal, not a mainnet ceremony.
See `docs/testnet-proof.md` for a recorded public run.

## 11. Platform-native signing

`./scripts/check-release-signing.sh` reports whether Android, Windows and
macOS signing material is present. It never prints secret values.

`./scripts/sign-platform-artifacts.sh` runs the native tools. With
`SIGN_MODE=owner` it signs only platforms whose secrets are configured and
skips the rest. With `SIGN_MODE=auto` it generates a local test identity for
any missing platform so the pipeline can be exercised end to end. A test
identity proves the signing and verification path; it is not trusted by
Windows SmartScreen, Apple Gatekeeper or Android's update system. See
`docs/release-signing.md`.

## 12. Sustained soak and security scans

```bash
python3 scripts/soak-testnet.py \
  --url https://node1.example.net --url https://node2.example.net \
  --minutes 30 --interval 15 --out /tmp/nocturne-soak

./scripts/security-scan.sh /tmp/nocturne-security
```

The soak fails on a stall, finality lag above three blocks, fewer than three
validators or fewer than two peers. The security scan runs `cargo audit` and
`cargo deny`; it is independent tooling, not a third-party audit. See
`docs/production-deployment.md`.

## Production checklist

- [ ] Unique validator key per host, backed up offline.
- [ ] `chain.bin` matches the genesis hash on every node.
- [ ] `--advertise` is the public URL, not loopback.
- [ ] At least one seed is reachable from every node.
- [ ] RPC token set and the port is behind TLS or a private network.
- [ ] Relay WAL directory is on persistent storage.
- [ ] Monitoring scrapes `/v1/metrics` for height, finality lag, peers and uptime.
- [ ] Release artifact checksum and Sigstore provenance verified.
- [ ] Platform-native signatures verified on Windows, macOS and Android.
- [ ] A 30-minute public soak passes `scripts/soak-testnet.py`.
- [ ] Every advertised peer record verifies against its Ed25519 identity.
