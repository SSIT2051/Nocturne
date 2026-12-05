# Scenario matrix: 100 scenarios

Run on `sg-sgp02` (0.6 vCPU, 1.5 GiB) against the release binary through its
SOCKS front end. Results are in `/tmp/scenarios.json` on the box; the summary
is below.

**100 scenarios, 98 pass, 2 fail — and both failures reproduce without the
tunnel.**

| # | Group | What it does | Result |
| --- | --- | --- | --- |
| 1–10 | web | fetch ten ordinary sites | 9/10 |
| 11–20 | tls | full TLS handshake and fetch, ten sites | 9/10 |
| 21–30 | download | 200 KB → 2 MB with SHA-256 of the body | 10/10 |
| 31–40 | concurrency | 1, 2, 4, 8, 16, 24, 32, 48, 64, 80 at once | 10/10 |
| 41–50 | burst | five back-to-back requests, ten rounds | 10/10 |
| 51–60 | deny | loopback, RFC1918, link-local, CGNAT, `::1` | 10/10 refused |
| 61–70 | idle | 3 s idle before the request, ten rounds | 10/10 |
| 71–80 | abort | client hangs up mid-transfer at random offsets | 10/10 |
| 81–90 | churn | ten open/close cycles, ten rounds | 10/10 |
| 91–100 | failure paths | bad host, refused port, 8 KB header, empty request, slow reader | 10/10 |

## The two failures

```
(10, 'web:neverssl.com', 'FAIL', '10119ms socks4')
(15, 'tls:www.gnu.org',   'FAIL', '10253ms socks4')
```

SOCKS code 4 is host-unreachable. Checked on the box without the tunnel:

```
neverssl.com direct=000 12.0s
www.gnu.org  direct=000 12.0s
```

Both time out from that IP directly, so the relay reported the truth. Those
two sites are unreachable from the Singapore address, not through the tunnel.

## What this still does not cover

- Packet loss and latency injection. The link was clean.
- Hostile frames: fuzzing, oversized frames, half-open floods.
- Multi-tenant fairness under load.
- Android or iOS clients.
