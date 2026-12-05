# Running Nocturne

## Self-test

```sh
cargo run --bin nocturne -- self-test
# ok: handshake and data packet completed
```

This runs a relay and a client in one process over loopback and moves a data
packet. It proves the transport; it does not touch a network device.

## Two processes

```sh
cargo run --release --bin nocturne -- relay --listen 127.0.0.1:1194 --cert-out /tmp/nocturne.der
cargo run --release --bin nocturne -- client --server 127.0.0.1:1194 --ca /tmp/nocturne.der
# connected to 127.0.0.1:1194
```

The relay writes its self-signed certificate; the client trusts exactly that
file. Neither process exits with an error if the handshake completes.

## What does not work yet

| Feature | State |
|---|---|
| Routing real traffic | not implemented — no device is attached |
| `/dev/net/tun` | written, never run (needs root) |
| Routes and DNS on the host | written, never run (needs root) |
| Interop with stock OpenVPN | never attempted |
| Desktop, mobile, browser clients | not built |

## Testing the device path on a real host

```sh
sudo ./target/release/nocturne relay --listen 0.0.0.0:1194 --cert-out /tmp/c.der
```

If that fails, the error names the cause: a missing `/dev/net/tun`, a
permission problem, or an `ip` command the kernel rejected. Report the message;
the adapter is the untested part.
