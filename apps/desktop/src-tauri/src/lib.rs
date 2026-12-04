//! Nocturne desktop shell.
//!
//! The window is the Next.js interface in `web/`. The shell owns exactly one
//! job: start and stop the local SOCKS5 front end that the interface talks to.
//! Keys stay in this process; the renderer only ever sees public information.
//!
//! Requires the Tauri toolchain (a system webview, `libwebkit2gtk`, and the
//! `tauri` CLI). See `apps/desktop/README.md`.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::{serve_socks, ClientConfig, Receipt};
use serde::{Deserialize, Serialize};
use tauri::State;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const RPC: &str = "http://127.0.0.1:8545";
const SOCKS_ADDR: &str = "127.0.0.1:1080";

#[derive(Default)]
struct TunnelState {
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    identity: Mutex<Option<Identity>>,
    running: std::sync::atomic::AtomicBool,
    telemetry: Arc<Mutex<Telemetry>>,
}

#[derive(Default, Clone, Copy)]
struct Telemetry {
    bytes_up: u64,
    bytes_down: u64,
    sessions: u64,
    started_at: u64,
    last_receipt_at: u64,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)]
struct RelayDto {
    address: String,
    endpoint: String,
    price_per_mb: u64,
    capacity_mbps: u32,
    #[serde(default)]
    region: String,
    identity_key: String,
    static_key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TunnelInfo {
    address: String,
    relay: String,
    socks: String,
    price_per_mb: u64,
}

fn decode32(value: &str, label: &str) -> Result<[u8; 32], String> {
    let bytes = hex::decode(value).map_err(|_| format!("{label} is not valid hex"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{label} must be 32 bytes"))
}

async fn fetch_relays() -> Result<Vec<RelayDto>, String> {
    let response = reqwest::get(format!("{RPC}/v1/relays"))
        .await
        .map_err(|e| format!("node unreachable: {e}"))?;
    response
        .json()
        .await
        .map_err(|e| format!("bad relay list: {e}"))
}

#[tauri::command]
async fn start_tunnel(
    state: State<'_, TunnelState>,
    relay: Option<String>,
) -> Result<TunnelInfo, String> {
    {
        let guard = state.task.lock().map_err(|_| "state poisoned")?;
        if guard.is_some() {
            return Err("tunnel is already running".into());
        }
    }

    let relays = fetch_relays().await?;
    let chosen = match relay {
        Some(endpoint) => relays
            .into_iter()
            .find(|candidate| candidate.endpoint == endpoint)
            .ok_or_else(|| "relay not found in the registry".to_string())?,
        None => relays
            .into_iter()
            .min_by_key(|candidate| candidate.price_per_mb)
            .ok_or_else(|| "no relays are registered".to_string())?,
    };

    let relay_addr: SocketAddr = chosen
        .endpoint
        .parse()
        .map_err(|_| "relay endpoint is not host:port".to_string())?;
    let identity = Identity::generate();
    let cfg = Arc::new(ClientConfig {
        identity: identity.clone(),
        static_key: StaticKey::generate(),
        relay_static: decode32(&chosen.static_key, "relay static key")?,
        relay_identity: decode32(&chosen.identity_key, "relay identity")?,
        relay_addr,
        handshake_timeout: Duration::from_secs(10),
        receipt_timeout: Duration::from_secs(10),
        relay_price_per_mb: Some(chosen.price_per_mb),
        channel: None,
    });

    let listener = TcpListener::bind(SOCKS_ADDR)
        .await
        .map_err(|e| format!("cannot bind {SOCKS_ADDR}: {e}"))?;
    let (tx, mut rx) = mpsc::channel::<Receipt>(64);
    let telemetry = state.telemetry.clone();
    let task = tauri::async_runtime::spawn(async move {
        tokio::spawn(async move {
            while let Some(receipt) = rx.recv().await {
                if let Ok(mut stats) = telemetry.lock() {
                    stats.bytes_up = stats.bytes_up.saturating_add(receipt.bytes_up);
                    stats.bytes_down = stats.bytes_down.saturating_add(receipt.bytes_down);
                    stats.sessions = stats.sessions.saturating_add(1);
                    stats.last_receipt_at = unix_now();
                }
            }
        });
        let _ = serve_socks(listener, cfg, tx).await;
    });

    *state.task.lock().map_err(|_| "state poisoned")? = Some(task);
    state
        .running
        .store(true, std::sync::atomic::Ordering::SeqCst);
    *state.identity.lock().map_err(|_| "state poisoned")? = Some(identity.clone());
    if let Ok(mut telemetry) = state.telemetry.lock() {
        *telemetry = Telemetry {
            started_at: unix_now(),
            ..Default::default()
        };
    }

    Ok(TunnelInfo {
        address: identity.address().to_string(),
        relay: chosen.endpoint,
        socks: SOCKS_ADDR.to_string(),
        price_per_mb: chosen.price_per_mb,
    })
}

#[tauri::command]
fn stop_tunnel(state: State<'_, TunnelState>) -> Result<(), String> {
    let mut guard = state.task.lock().map_err(|_| "state poisoned")?;
    if let Some(task) = guard.take() {
        task.abort();
    }
    state
        .running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut telemetry) = state.telemetry.lock() {
        telemetry.started_at = 0;
    }
    Ok(())
}

#[tauri::command]
fn tunnel_status(state: State<'_, TunnelState>) -> Result<serde_json::Value, String> {
    let running = state.running.load(std::sync::atomic::Ordering::SeqCst);
    let address = state
        .identity
        .lock()
        .map_err(|_| "state poisoned")?
        .as_ref()
        .map(|identity| identity.address().to_string());
    let telemetry = state
        .telemetry
        .lock()
        .map(|telemetry| *telemetry)
        .unwrap_or_default();
    Ok(serde_json::json!({
        "running": running,
        "address": address,
        "socks": SOCKS_ADDR,
        "bytesUp": telemetry.bytes_up,
        "bytesDown": telemetry.bytes_down,
        "sessions": telemetry.sessions,
        "startedAt": telemetry.started_at,
        "lastReceiptAt": telemetry.last_receipt_at,
    }))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(TunnelState::default())
        .invoke_handler(tauri::generate_handler![
            start_tunnel,
            stop_tunnel,
            tunnel_status
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the Nocturne shell");
}
