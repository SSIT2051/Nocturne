// Nocturne browser extension service worker.
//
// The extension does not implement the tunnel. It points the browser's SOCKS5
// setting at the local Nocturne front end (127.0.0.1:1080), which is the same
// proxy the desktop app exposes. Everything that touches keys or the ledger
// stays in the Rust daemon; this file only flips a switch and reads status.

const RPC = "http://127.0.0.1:8545";
const SOCKS_HOST = "127.0.0.1";
const SOCKS_PORT = 1080;

async function setProxy(enabled) {
  if (enabled) {
    await chrome.proxy.settings.set({
      value: {
        mode: "fixed_servers",
        rules: {
          singleProxy: { scheme: "socks5", host: SOCKS_HOST, port: SOCKS_PORT },
          bypassList: ["127.0.0.1", "localhost", "<local>"],
        },
      },
      scope: "regular",
    });
  } else {
    await chrome.proxy.settings.clear({ scope: "regular" });
  }
  await chrome.storage.local.set({ enabled });
  await chrome.action.setBadgeText({ text: enabled ? "ON" : "" });
  await chrome.action.setBadgeBackgroundColor({ color: enabled ? "#8b5cf6" : "#00000000" });
}

async function readStatus() {
  const stored = await chrome.storage.local.get({ enabled: false });
  const out = { enabled: stored.enabled, rpc: false, status: null };
  try {
    const response = await fetch(`${RPC}/v1/status`, { cache: "no-store" });
    if (response.ok) {
      out.status = await response.json();
      out.rpc = true;
    }
  } catch {
    out.rpc = false;
  }
  return out;
}

chrome.runtime.onInstalled.addListener(async () => {
  const stored = await chrome.storage.local.get({ enabled: false });
  await setProxy(stored.enabled);
  chrome.alarms.create("status", { periodInMinutes: 1 });
});

chrome.runtime.onStartup.addListener(async () => {
  const stored = await chrome.storage.local.get({ enabled: false });
  await setProxy(stored.enabled);
});

chrome.alarms.onAlarm.addListener(async (alarm) => {
  if (alarm.name !== "status") return;
  const { rpc } = await readStatus();
  await chrome.action.setBadgeText({
    text: rpc ? "ON" : "",
  });
});

chrome.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  (async () => {
    switch (message.type) {
      case "getState":
        sendResponse(await readStatus());
        break;
      case "connect":
        await setProxy(true);
        sendResponse(await readStatus());
        break;
      case "disconnect":
        await setProxy(false);
        sendResponse(await readStatus());
        break;
      default:
        sendResponse({ error: "unknown message" });
    }
  })();
  return true;
});
