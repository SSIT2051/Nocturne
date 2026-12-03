# Nocturne desktop shell

A thin Tauri 2 wrapper around the interface in `web/`. The shell starts the
local SOCKS5 front end in-process and hands the renderer public status only.

## Requirements

- Rust 1.82+
- Node 20+
- Tauri system dependencies: `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`, and `build-essential`
  (Debian/Ubuntu), or the platform equivalent.
- `cargo install tauri-cli --version "^2"`

## Run

```bash
# terminal 1: a node and a relay
cargo run -p nocturne-node -- devnet

# terminal 2: the desktop window
cd apps/desktop
npm install
npm run dev
```

The interface calls `start_tunnel` when you press Connect. The command reads the
relay registry from the local node, pins the relay's Ed25519 identity and X25519
static key, and opens `127.0.0.1:1080`.

## Build

```bash
cd apps/desktop
npm run build
```

Bundles land in `src-tauri/target/release/bundle/`.

The desktop build is not exercised in CI yet because the Tauri system
dependencies are heavy; the tunnel itself is covered by `nocturne-tunnel`'s
integration tests.
