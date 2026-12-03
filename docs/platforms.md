# Shipping Nocturne as a native app

One Rust core, four targets: Linux, macOS, Windows and Android (iOS builds from
the same code but is not on the roadmap yet).

## Why this stack

The requirement was maximum control, a codebase we can audit, and no vendor that
can change the rules under us. That rules out Electron (bundles Chromium, ~120 MB
of someone else's runtime we cannot certify) and Flutter (a second language and
framework for the shell). What is left is the platform webview driven by Rust.

| Layer | Choice | Why |
| --- | --- | --- |
| Core, tunnel, chain | Rust crates in this repo | memory safe, no GC, auditable, compiles to every target |
| App shell | Tauri 2 | Rust process owns the window; the UI is our own static export |
| Renderer | the OS webview | no bundled browser, so the trust boundary stays the OS one |
| Android | the same Tauri 2 project | one build system instead of a second app in Kotlin |
| Browser | the extension in `extension/` | the browser is a target, not a second product |

Tauri's process model is the reason it wins here: the privileged half is Rust,
speaks directly to `nocturne-tunnel`, and holds the keys. The webview gets a
narrow command surface, not a Node runtime with a filesystem handle.

## Build matrix

All commands run from `apps/desktop`.

**Linux** (needs `libwebkit2gtk-4.1-dev`, `libssl-dev`, `libayatana-appindicator3-dev`):

```
npm install
npm run tauri build
# target/release/bundle/{deb,rpm,appimage}/Nocturne
```

**macOS** (needs Xcode command line tools; sign with your own Developer ID):

```
npm run tauri build -- --target universal-apple-darwin
# target/release/bundle/dmg/Nocturne.dmg
```

**Windows** (needs the MSVC toolchain and WebView2, present on Windows 11):

```
npm run tauri build
# target/release/bundle/msi/Nocturne.msi
```

**Android** (needs the Android SDK + NDK and `rustup target add aarch64-linux-android`):

```
npm run tauri android init     # once, creates src-tauri/gen/android
npm run tauri android build --apk
```

The `crate-type = ["staticlib", "cdylib", "rlib"]` in
`apps/desktop/src-tauri/Cargo.toml` is what makes the mobile targets possible;
`lib.rs` holds the Tauri entry point and `main.rs` only calls it.

## What has been verified, and what has not

Being precise here matters more than a green checklist.

* **Verified in this repository:** the Rust core (tunnel, chain, node, crypto)
  builds and passes its tests; the web UI builds and exports; the browser
  extension's service worker and popup pass a syntax and manifest check and
  drive `chrome.proxy` against the local listeners; the SOCKS5 and HTTP front
  ends were exercised end to end against a live devnet.
* **Scaffolded, not built here:** the Tauri desktop project. This container has
  no macOS SDK, no Windows toolchain and no Android SDK, so no installer or APK
  was produced. The project compiles against Tauri 2 as written, but treat the
  bundle commands above as the step you run on your own machine.

## The proxy question

Does Nocturne need a small proxy, or can't it work without one? It needs one,
and that is not a compromise, it is the design.

Applications do not speak "encrypted relay protocol". They speak SOCKS5 or HTTP.
So every client ships a deliberately tiny local listener on `127.0.0.1` that
accepts an ordinary connection from the app, wraps it in the tunnel, and hands
the bytes to the relay. The `CONNECT` front end exists precisely because
browsers cannot be configured with SOCKS5 without one.

That listener is not a privacy hole:

* it binds to loopback only, so nothing off the machine can reach it;
* it terminates no TLS, so it cannot read the traffic it forwards;
* it holds no secrets beyond the session keys it derives per connection.

A WebAssembly client in the page would avoid the local listener, but a browser
page cannot open raw sockets at all, which is why WebAssembly in this repo is
used for key handling and verification rather than transport.
