# Architecture

Nocturne carries IP packets inside an OpenVPN-shaped tunnel. This document
describes the layers as built, in the order a packet meets them.

## Layers

```
  host stack
      │  IP packet
  ┌───▼────────────────┐
  │ TunDevice          │  tun.rs   SimulatedTun (tests) / LinuxTun (/dev/net/tun)
  └───┬────────────────┘
      │  pump_tunnel
  ┌───▼────────────────┐
  │ DataChannel        │  data.rs  ChaCha20-Poly1305, 64-bit id, replay window
  └───┬────────────────┘
      │  P_DATA_V2 packet
  ┌───▼────────────────┐
  │ UdpLink            │  link.rs  real socket, read timeout, refuses garbage
  └───┬────────────────┘
      │  datagram
  ┌───▼────────────────┐
  │ Session            │  session.rs  control + data on one peer
  └───┬────────────────┘
      │  TLS records
  ┌───▼────────────────┐
  │ Control packets    │  lib.rs / stream.rs  opcode, session id, ack, packet id
  └───┬────────────────┘
      │
  rustls handshake → key method 2 → key split → data channel keys
```

## Handshake

1. The client sends `P_CONTROL_HARD_RESET_CLIENT_V2`.
2. A rustls TLS session runs **inside** control packets: each TLS record is
   split into chunks of at most `CHUNK` bytes, one control packet per chunk.
3. Inside TLS the client sends a key-method-2 request; the server answers with
   its reply. The password never appears in a log.
4. Both sides expand the TLS exporter secret through the TLS 1.0 PRF into
   four key-id slots, so a renegotiation can overlap keys.
5. Data packets use the slot for the current key id.

## Relay

`RelayServer` accepts the first datagram on its socket, creates a server
session for that peer, and drives the handshake. `Relay::pump` then moves a
packet each way between the tunnel and an outbound socket.

## Configuration

The server's pushed options (`ifconfig`, `route`, `dhcp-option DNS`) are parsed
by `parse_pushed` and applied through `ConfigApplier`. `LinuxConfigApplier`
issues `ip addr`, `ip link`, `ip route` and writes the resolver file. It needs
root; the tests assert the exact argv with an injected runner instead.

## What is not here

- Route and DNS application has never run against a real kernel.
- `LinuxTun` has never opened a device.
- No packet has been exchanged with a real OpenVPN peer.
- No client application, UI, onboarding, economy, monitoring or signing.
