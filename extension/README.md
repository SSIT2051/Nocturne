# Nocturne browser extension

A Manifest V3 extension that points the browser at the local Nocturne SOCKS5
front end. It is a switch, not a tunnel: the daemon holds the keys, opens the
handshake and signs the receipts.

## Why it works this way

Chrome extensions cannot open raw TCP sockets, and running the tunnel inside a
service worker would mean holding keys in a place with no memory protection and
a lifecycle the browser controls. Instead the extension sets
`chrome.proxy` to `socks5://127.0.0.1:1080`, which is the same front end the CLI
and the desktop app expose. One implementation, one place where keys live.

## Install (unpacked)

1. Start a node and a front end:

   ```bash
   cargo run -p nocturne-node -- devnet
   ```

2. Open `chrome://extensions`, enable **Developer mode**.
3. Choose **Load unpacked** and select this `extension/` directory.
4. Click the toolbar icon and press **Connect this browser**.

The badge shows `ON` while the proxy setting is active. Press **Disconnect** to
clear it.

## Permissions

| Permission | Why |
| --- | --- |
| `proxy` | set and clear the SOCKS5 proxy |
| `storage` | remember whether the tunnel was on |
| `alarms` | refresh the badge once a minute |
| `host_permissions` for `127.0.0.1:8545` | read chain status from the local node |

No analytics, no remote hosts, no content scripts.

## Files

```
manifest.json    MV3 manifest
background.js    proxy switch and status polling
popup.html       popup markup
popup.css        dark theme matching the web interface
popup.js         popup logic
icons/           16, 48 and 128 px icons
```
