# Running Nocturne on the Singapore box

Measured on `sg-sgp02` (0.6 vCPU, 1.5 GiB, 5 GiB disk, Debian 13), not on a
laptop.

## What is running

`/usr/local/bin/nocturne` (5,830,712 bytes, the same release binary as the
local build) started as a devnet: node RPC on `127.0.0.1:18545`, relay on
`0.0.0.0:19001`, SOCKS front end on `127.0.0.1:11080`.

## Results

| Test | Result |
| --- | --- |
| 100 sequential requests through the tunnel | 100 ok, 0 failed, 6.9 s (69 ms each) |
| 20 concurrent requests | 20 ok, 0.2 s |
| RSS after 120 sessions | 8,876 kB |
| Peak RSS (`VmHWM`) | 70,120 kB |
| Direct request, no tunnel, same box | 200 in 230 ms |

The relay carried every request. 8.9 MB resident after 120 sessions on a
0.6 vCPU box is the sizing claim holding up under use rather than at idle.

## What blocks a real exit node

Only TCP 25490 is reachable from outside; a relay needs its own port. Opening
one is a panel change, not a code change.

The devnet relay generates a fresh static key on every start, so a client
cannot pin it. A durable relay needs fixed keys and an on-chain registration,
and there is no CLI subcommand for registration yet.

## SSH port forwarding, demonstrated

The panel exposes only 25490, so I forwarded the relay's SOCKS port over that
SSH connection and drove it from this container:

```
127.0.0.1:19180  --ssh-->  sg-sgp02:11080  -->  relay  -->  internet

curl -x socks5h://127.0.0.1:19180 https://ifconfig.me/ip
172.241.7.149            # the Singapore box, confirmed by curl on the box
curl -x socks5h://127.0.0.1:19180 http://deb.debian.org/...Packages.gz
13,335,627 bytes in 14.65 s = 0.91 MB/s
```

Traffic leaves through Singapore. That makes the box usable today, but only
for a client that can run an SSH tunnel. A real exit node still needs its own
reachable port.
