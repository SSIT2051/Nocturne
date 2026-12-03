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

Bundles land in `target/release/bundle/` at the repository root: `.deb` and
`.rpm` on Linux, `.dmg` on macOS, `.msi`/`.exe` on Windows.

Linux needs the WebKit and GTK development packages:

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev \
  libayatana-appindicator3-dev librsvg2-dev
```

## Android

The same interface ships as an APK. One-time setup needs a JDK 17, the Android
SDK with `platforms;android-34`, `build-tools;34.0.0` and an NDK, plus the Rust
targets:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi \
  i686-linux-android x86_64-linux-android
npm run android:init
npm run android:build
```

`NDK_HOME` must point at the installed NDK. The APK lands in
`src-tauri/gen/android/app/build/outputs/apk/`. `.github/workflows/build.yml`
does this on every push, alongside the three desktop installers, and uploads
each artifact.
