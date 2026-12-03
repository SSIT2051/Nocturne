# Shipping Nocturne on every platform

One Rust core, one design system, a native body per platform. The core crates
(`nocturne-crypto`, `nocturne-wire`, `nocturne-tunnel`, `nocturne-chain`,
`nocturne-node`) are shared by everything below; only the interface layer and
the operating-system integration differ.

| Platform | Body | Tunnel integration | Status |
| --- | --- | --- | --- |
| Web | Next.js static export in `web/` | local SOCKS/HTTP front end | shipping |
| Linux | Tauri 2 shell over the same export | in-process SOCKS front end | shipping |
| macOS | Tauri 2 shell over the same export | in-process SOCKS front end | shipping |
| Windows | Tauri 2 shell over the same export | in-process SOCKS front end | shipping |
| Android | Kotlin + Jetpack Compose in `apps/android/` | `VpnService` + userspace stack in `nocturne-tun` | shipping |
| Browser | MV3 extension in `extension/` | `chrome.proxy` to the local front end | shipping |

The web export is the design reference. Every other body reproduces the same
screens, the same four onboarding steps and the same tokens (see
`web/src/app/globals.css`): ink `#08080A`, panel `#111115`, foreground
`#E9E9EE`, accent `#4F86F7`, and the monospace treatment for addresses, keys
and rates.

## Android

`apps/android` is a real Android application, not a WebView. Compose draws the
interface; `NocturneVpnService` owns the tunnel.

```
cd apps/android
gradle assembleDebug        # needs the Android SDK and the .so files below
```

The native libraries come from the workspace:

```
cargo ndk -t arm64-v8a -t x86_64 \
  -o apps/android/app/src/main/jniLibs \
  build -p nocturne-mobile --release
```

`nocturne-mobile` exposes four JNI entry points: start the SOCKS front end,
hand it a TUN descriptor, stop, and read counters. Everything else — the
handshake, the AEAD framing, the TCP state machine — stays in Rust.

### How the Android tunnel works

`VpnService` hands the app a file descriptor carrying raw IPv4 packets. The
kernel is out of the loop, so `nocturne-tun` (smoltcp) terminates TCP itself:

1. a SYN is snooped as it leaves the descriptor, and a listening socket is
   opened for that destination;
2. once the flow is established, a thread dials the local SOCKS front end,
   which already speaks the Nocturne relay protocol;
3. bytes are pumped in both directions through the socket pair;
4. DNS on UDP port 53 is rewritten as DNS over TCP and pushed through the same
   front end, because a SOCKS `CONNECT` cannot carry UDP and plaintext DNS
   would leak every domain anyway.

Only TCP and DNS are forwarded. QUIC and other UDP traffic is dropped, so apps
fall back to TCP. That is a deliberate trade: nothing leaves the device in
clear text, at the cost of some latency on sites that insist on UDP.

The kill switch maps to `Builder.setBlocking(true)`, which drops packets while
the tunnel is down instead of letting them out unprotected.

### What is verified

* `cargo test -p nocturne-tun` covers the packet path: a synthetic SYN is
  recognised, a listener answers with a SYN-ACK, and the SOCKS handshake is
  exercised against a local proxy.
* `cargo test --workspace` covers the relay, chain and crypto crates.
* CI assembles the APK for `arm64-v8a` and `x86_64` and asserts both libraries
  are inside it.

Not verified: behaviour on a physical handset. The stack is exercised against
synthetic packets, not a live radio.

## Desktop

The Tauri 2 shell keeps the privileged half in Rust: it owns the window, speaks
to `nocturne-tunnel` directly, and exposes a narrow command surface to the
webview. Build commands live in `apps/desktop`.

```
npm install
npm run tauri build
```

Linux needs `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev` and
`librsvg2-dev`; macOS needs the Xcode command line tools; Windows needs the
MSVC toolchain and WebView2.

## Browser extension

`extension/` is Manifest V3 and drives `chrome.proxy` against the same local
listeners. It ships no keys and holds no state beyond the profile the page
writes.

## The desktop client is native too

`apps/desktop-native` is the client that ships on Linux, macOS and Windows. It is
one Rust binary per platform: winit for the window, glow for the surface, egui
for the widgets. There is no webview, no JavaScript engine and no HTTP server
inside the process; the tunnel, the relay and the counters are the same crates
the node runs.

| Platform | Window | Renderer | Built by CI |
| --- | --- | --- | --- |
| Linux | winit / X11 or Wayland | GL via glutin | `desktop-native (ubuntu-22.04)` |
| macOS | winit / Cocoa | GL via glutin | `desktop-native (macos-latest)` |
| Windows | winit / Win32 | GL via glutin | `desktop-native (windows-2022)` |

Each job runs `cargo test -p nocturne-native`, builds the release binary and
uploads it. The Linux job also launches the binary under Xvfb and checks that
the window survives, because a client that builds but cannot open a window is
not a client.

The engine is split from the window (`src/engine.rs`, `src/lib.rs`) so the
tunnel path is tested without a display: `tests/tunnel.rs` starts a relay,
points the engine at it, drives a SOCKS5 request through the front end the
engine opened and asserts the byte counters.

### What the native client does

- Onboarding: welcome, the earn question, a twelve-word phrase, a display name.
- VPN page: connect and disconnect, the SOCKS address, relay, sessions, bytes.
- Earn page: the hosted relay's sessions, forwarded bytes and earned units,
  with the price per MiB.
- Settings: node RPC, relay port, display name, connect on launch, and the
  protocol summary.
- Hosted relay: with "serve peers while disconnected" on, the binary runs
  `nocturne_tunnel::serve_relay` on a background runtime, signs receipts with
  the phrase-derived identity and counts what it earned.

The phrase lives in `profile.json` under the platform config directory with
mode 0600 on Unix. It is the signing key for this device, so it is never sent
anywhere; the interface only ever shows the public address.

### Still not native

The Tauri shell in `apps/desktop` still hosts the web export and remains the
place where the Next.js interface is packaged. Platform-widget shells (GTK4 on
Linux, SwiftUI on macOS, WinUI on Windows) would replace the windowing layer
only; the tunnel and the engine stay as they are. Nothing in the shipping
client depends on a browser engine, which is the property that matters here.

## Why a local listener at all

Applications do not speak "encrypted relay protocol"; they speak SOCKS5 or
HTTP. Every client therefore ships a small listener on `127.0.0.1` that accepts
an ordinary connection, wraps it in the tunnel, and hands the bytes to the
relay. It binds to loopback only, terminates no TLS, and holds no secrets
beyond the per-session keys it derives.
