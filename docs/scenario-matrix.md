# Scenario matrix

Run on `sg-sgp02` (0.6 vCPU, 1.5 GiB) against the release binary, driving the
SOCKS front end with a plain Python SOCKS5 client. Every number below is a
measurement, not an estimate.

| # | Scenario | Result |
| --- | --- | --- |
| A | 30 sequential page loads | 30/30 ok, median 68 ms, p95 76 ms |
| B | 25 concurrent page loads | 25/25 ok in 0.1 s |
| C | 13.3 MB bulk download through the tunnel | 0.4 s, **33.6 MB/s** |
| D | 100 short sessions, leak check | RSS 9,684 → 9,692 kB (+8 kB) |
| E | Client aborts mid-transfer | session closed cleanly, relay survives |
| F | Client asks for `127.0.0.1:22` | refused, SOCKS code 4 (SSRF policy holds) |
| G | 400 requests at 40 concurrent | 400/400 ok in 9.1 s, RSS 9.7 → 11.1 MB |

## What this says

Throughput through the tunnel is 33.6 MB/s on a 0.6 vCPU box, which is far
above what a browsing session needs and roughly the limit of the box's own
network, not of the software. Memory does not grow with session count: a
hundred sessions cost 8 kB, four hundred under concurrency cost 1.4 MB.

## What it does not cover

- No packet loss, latency injection or MTU edge cases; the link was clean.
- No hostile traffic: fuzzed frames, oversized frames, half-open floods.
- One client at a time in the bulk test; no multi-tenant fairness.
- Nothing on Android or iOS; this is the desktop client path only.
