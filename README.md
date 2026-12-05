<p align="center">
  <img src="assets/logo.png" width="128" alt="Nocturne">
</p>

<h1 align="center">Nocturne</h1>

<p align="center">A privacy VPN built on OpenVPN, written in Rust.</p>

## Status

**This is a transport core, not a working VPN.** There is no client, no
relay, no tunnel device and no user interface yet. Nothing in this
repository will route your traffic today.

What exists is `crates/nocturne-ovpn`: the protocol layers an OpenVPN peer
needs, each covered by tests that run without a network.

## What is implemented

| Layer | Notes |
|---|---|
| Packet framing | opcode/key-id header byte, `P_DATA_V2` prefix |
| Control packets | session id, ack array, packet id |
| Reliability | ordering, replay refusal, bounded ack list |
| Key method 2 | request/reply messages, password never printed |
| Key expansion | TLS 1.0 PRF, four key-id slots, session-bound |
| Key rotation | overlapping key ids across a renegotiation |
| Data channel | ChaCha20-Poly1305, sliding replay window |
| Control channel | rustls handshake carried inside control packets |
| Transport | UDP socket with read timeout and malformed-datagram refusal |

## What is not implemented

- a client driver (control loop, data loop)
- a relay that accepts connections and forwards
- a TUN device with route and DNS push
- any test against a real OpenVPN server
- desktop, mobile and browser applications
- onboarding, settings, monitoring, release signing

## Build and test

```sh
cargo test --workspace
cargo build --release
```

## Licence

MIT. Maintained by Tahmid Ibrahim.
