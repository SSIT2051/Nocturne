# Running a paid relay on a small box

A "paid node" is two programs that can live on the same machine or on two:

| Process | Command | What it does |
| --- | --- | --- |
| relay | `nocturne-node relay --listen 0.0.0.0:9000 --key <hex> --price-per-mb 1000` | Accepts sealed sessions from clients, forwards them, signs receipts |
| node (optional) | `nocturne-node node --key <hex> --rpc 127.0.0.1:8545` | Chain RPC, validator loop, gossip with peers |

If you only want to **earn**, run the relay and point `--rpc` at somebody
else's node. You do not need to validate, and you do not need the chain state
on disk.

## Minimum and comfortable sizes

These are engineering estimates for the relay process, not measurements — the
container I built this in lost its toolchain before I could run the numbers.
The method to check them on your own box is at the bottom.

| Resource | Absolute minimum | Comfortable | Notes |
| --- | --- | --- | --- |
| CPU | 0.25 vCPU | 1 vCPU | The relay is I/O bound: one task per flow, no hashing on the data path except per-session keys |
| RAM | 192 MB | 512 MB | ~32 KiB of buffers per active flow; 100 concurrent flows ≈ 8–10 MB of buffers plus runtime overhead |
| Disk | 2 GB | 5 GB | The binary is a few MB stripped; the rest is logs, receipts and the OS |
| Bandwidth | 10 Mbps | 100 Mbps | Each client flow costs roughly 2× its own throughput (in and out) |

A 1 vCPU / 512 MB / 5 GB instance handles a few hundred concurrent flows and
roughly 50–100 Mbps of forwarded traffic. Below 0.5 vCPU the accept loop and
the per-flow tasks start competing; it still works, it just serves fewer
people.

The chain node is the heavier of the two: budget 1 vCPU / 1 GB and let the
data directory grow with the chain. Keep it on a different host if the relay
is the thing you care about.

## Disk growth

- Logs dominate. A relay that logs every session at `info` can write hundreds
  of MB a day under load. Set `RUST_LOG=nocturne_node=warn` in production and
  rotate.
- Receipts are tiny (a few hundred bytes each) and are the thing you must not
  lose, because they are what you settle against.
- The relay keeps no per-client state; there is no database to compact.

## systemd unit (relay only, 0.5 CPU, 512 MB)

Copy `deploy/nocturne-relay.service`, then put the seed in
`/etc/nocturne/relay.env` as `NOCTURNE_KEY=<hex>` with mode 0600 and owner
`nocturne`. The binary reads the key from the environment, so nothing secret
appears on the command line:

```bash
sudo systemctl enable --now nocturne-relay
systemctl status nocturne-relay
journalctl -u nocturne-relay -f
```

## Container

`deploy/docker-compose.relay.yml` pins `cpus: "0.5"` and `mem_limit: 512m`, so
the relay cannot take the box down with it. Export `NOCTURNE_KEY` before
`docker compose up`; the file refuses to start without it.

## Measuring on your own machine

```bash
/usr/bin/time -v ./nocturne-node relay --key <hex> --listen 0.0.0.0:9000 &
ps -o rss=,pcpu= -C nocturne-node          # resident set and CPU once loaded
cat /proc/$(pgrep -f 'nocturne-node relay')/status | grep -E 'VmRSS|VmHWM'
```

Run a load test through a SOCKS client for ten minutes and watch `VmHWM`. If
it stays flat, the numbers above hold; if it climbs, that is a leak and should
be filed before you take money for the service.

## What is still missing before you charge anyone

- Receipts are signed and counted but **nothing submits them on chain yet**.
  Until that lands, "earning" means a signed IOU, not a balance.
- Release artifacts are unsigned; build from source or verify the commit
  yourself.
- There is no gossip layer, so a relay learns peers from the node it is
  pointed at, not from the network.
