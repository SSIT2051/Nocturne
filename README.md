<p align="center">
  <img src="assets/logo.png" width="128" alt="Nocturne">
</p>

<h1 align="center">Nocturne</h1>

<p align="center">
  Private internet access that pays the people who carry it.<br>
  A peer-to-peer relay network with its own ledger, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/SSIT2051/Nocturne/actions/workflows/build.yml"><img alt="build" src="https://github.com/SSIT2051/Nocturne/actions/workflows/build.yml/badge.svg"></a>
  <a href="https://github.com/SSIT2051/Nocturne/actions/workflows/cli.yml"><img alt="cli" src="https://github.com/SSIT2051/Nocturne/actions/workflows/cli.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="license" src="https://img.shields.io/badge/license-MIT-7c5cff"></a>
</p>

---

Nocturne carries your traffic through relays run by strangers, and pays those
strangers in a currency the network issues itself. There is no account, no
invoice and no middleman. A client buys a short-lived token, a relay carries
the bytes, and the relay settles what it earned against a signed receipt.

It is also a **hobby project**. It is a working prototype with real tests and
real measurements, not a hardened product. Read [Status](#status) before you
trust it with anything that matters.

## How it fits together

```
   your device                  relay                      destination
  ┌───────────┐   X25519 +  ┌───────────┐    plain TCP   ┌───────────┐
  │  client   │  ChaCha20   │   relay   │ ────────────▶  │    web    │
  │  (SOCKS)  │ ──────────▶ │  (exit)   │                └───────────┘
  └─────┬─────┘             └─────┬─────┘
        │ token                   │ signed receipt
        ▼                         ▼
  ┌──────────────────────────────────────┐
  │  chain: accounts, stake, receipts    │
  └──────────────────────────────────────┘
```

| Crate | What it does |
| --- | --- |
| `nocturne-crypto` | keys, addresses, AEAD, receipts |
| `nocturne-wire` | framing and handshake |
| `nocturne-tunnel` | client, relay, session, policy |
| `nocturne-chain` | ledger, transactions, staking |
| `nocturne-node` | `nocturne` CLI: node, relay, socks, wallet |
| `nocturne-tun` | TUN device for full-device routing |
| `nocturne-mobile` | Android JNI surface |
| `nocturne-wasm` | browser surface |

## One CLI, every desktop and phone platform

The same `nocturne` binary runs as a client, a relay or a node. CI builds it
for each platform and attaches the binaries to every release:

| Platform | Target | Ships as |
| --- | --- | --- |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `nocturne-linux-x86_64` |
| Linux arm64 | `aarch64-unknown-linux-gnu` | `nocturne-linux-aarch64` |
| macOS Intel | `x86_64-apple-darwin` | `nocturne-macos-x86_64` |
| macOS Apple silicon | `aarch64-apple-darwin` | `nocturne-macos-arm64` |
| Windows x86_64 | `x86_64-pc-windows-msvc` | `nocturne-windows-x86_64.exe` |
| Android | `aarch64-linux-android` | inside the APK |

Builds happen in GitHub Actions only. Nothing is compiled on a server by hand.

```bash
nocturne keygen --phrase "your twelve words" --account browse
nocturne wallet unlock --rpc http://127.0.0.1:8545
nocturne socks --relay host:9000 --token "$NOCTURNE_TOKEN"
```

## Status

Working today: the tunnel, token gating, receipts and settlement, a devnet,
the SOCKS front end, and a signed Android APK. Measured on a 0.6 vCPU box:
33.6 MB/s bulk through the tunnel, 400 requests at 40 concurrent with no
failures, flat memory across sessions.

Not done yet: gossip between nodes, multi-hop routing, obfuscation, split
tunnelling on Android and web, native GTK4/SwiftUI/WinUI shells, release
signing with a real key, and an external audit. [docs/](docs) says what was
measured and what was not.

## Documentation

- [Protocol](docs/protocol.md)
- [Threat model](docs/threat-model.md)
- [Platforms](docs/platforms.md)
- [Settlement](docs/settlement.md)
- [Token security review](docs/token-security.md)
- [Scenario matrix](docs/scenario-matrix.md)
- [Node sizing](docs/node-sizing.md)
- [Android release](docs/android-release.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Small, tested, explained changes land
fastest.

## License

MIT. See [LICENSE](LICENSE).

---

<p align="center">
  <sub>
    Nocturne is a hobby project by <strong>Tahmid Ibrahim</strong>, who maintains it and leads development.
  </sub>
</p>
