const toggle = document.getElementById("toggle");
const badge = document.getElementById("badge");
const tunnel = document.getElementById("tunnel");
const height = document.getElementById("height");
const rpc = document.getElementById("rpc");

let enabled = false;

function render(state) {
  enabled = Boolean(state.enabled);
  badge.textContent = enabled ? "on" : "off";
  badge.className = `pill ${enabled ? "on" : "off"}`;
  tunnel.textContent = enabled ? "routed" : "idle";
  toggle.textContent = enabled ? "Disconnect" : "Connect this browser";
  toggle.classList.toggle("active", enabled);

  toggle.title = enabled
    ? "Stop routing this browser"
    : "Send this browser through the local Nocturne proxy";

  if (state.rpc && state.status) {
    height.textContent = Number(state.status.height).toLocaleString("en-US");
    rpc.textContent = `reachable · ${state.status.relays} relays`;
  } else {
    height.textContent = "—";
    rpc.textContent = "not detected";
  }
}

async function send(type) {
  return chrome.runtime.sendMessage({ type });
}

toggle.addEventListener("click", async () => {
  const next = enabled ? "disconnect" : "connect";
  render(await send(next));
});

render(await send("getState"));
