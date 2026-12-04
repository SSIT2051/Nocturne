//! Everything that talks to the network: relay discovery, the local SOCKS
//! front end, and the relay this machine hosts while it is idle.
//!
//! The UI thread never blocks. Each start returns an abort handle and shares a
//! snapshot through `Arc<Mutex<Shared>>`; the window polls the snapshot.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nocturne_crypto::{identity_from_phrase, static_key_from_phrase, Identity, StaticKey};
use nocturne_tunnel::{
    serve_relay, serve_socks_with, ClientConfig, ClientPolicy, Receipt, RelayConfig, RelaySnapshot,
    RelayStats,
};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

#[derive(Debug, Clone, Deserialize)]
pub struct Relay {
    pub endpoint: String,
    pub price_per_mb: u64,
    #[serde(default)]
    pub capacity_mbps: u64,
    #[serde(default)]
    pub region: String,
    pub identity_key: String,
    pub static_key: String,
}

#[derive(Debug, Clone, Default)]
pub struct TunnelSnapshot {
    pub relay: String,
    pub socks: String,
    pub sessions: u64,
    pub bytes: u64,
}

#[derive(Debug, Default)]
pub struct Shared {
    pub relays: Vec<Relay>,
    pub tunnel: Option<TunnelSnapshot>,
    pub hosted: Option<RelaySnapshot>,
    pub host_addr: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub address: Option<String>,
}

impl Shared {
    pub fn note(&mut self, message: impl Into<String>) {
        self.status = message.into();
        self.error = None;
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.error = Some(message.into());
    }
}

pub struct Engine {
    rt: tokio::runtime::Runtime,
    pub shared: Arc<Mutex<Shared>>,
    tunnel: Option<AbortHandle>,
    host: Option<AbortHandle>,
}

fn parse_identity(phrase: &str, account: &str) -> Result<(Identity, StaticKey), String> {
    if phrase.split_whitespace().count() < 12 {
        return Err("the recovery phrase needs twelve words".into());
    }
    let identity = identity_from_phrase(phrase, account).map_err(|e| e.to_string())?;
    let static_key = static_key_from_phrase(phrase, account).map_err(|e| e.to_string())?;
    Ok((identity, static_key))
}

fn decode32(value: &str, label: &str) -> Result<[u8; 32], String> {
    let bytes = hex::decode(value).map_err(|_| format!("{label} is not hex"))?;
    bytes
        .try_into()
        .map_err(|_| format!("{label} must be 32 bytes"))
}

fn build_client(
    identity: &Identity,
    static_key: &StaticKey,
    relay: &Relay,
) -> Result<Arc<ClientConfig>, String> {
    let addr: SocketAddr = relay
        .endpoint
        .parse()
        .map_err(|_| format!("relay endpoint {} is not host:port", relay.endpoint))?;
    Ok(Arc::new(ClientConfig {
        identity: identity.clone(),
        static_key: static_key.clone(),
        relay_static: decode32(&relay.static_key, "relay static key")?,
        relay_identity: decode32(&relay.identity_key, "relay identity key")?,
        relay_addr: addr,
        handshake_timeout: Duration::from_secs(10),
        receipt_timeout: Duration::from_secs(10),
        relay_price_per_mb: Some(relay.price_per_mb),
        channel: None,
    }))
}

/// The front end and its counter, shared by both connect paths.
async fn run_tunnel(
    identity: Identity,
    static_key: StaticKey,
    relay: Relay,
    policy: ClientPolicy,
    shared: Arc<Mutex<Shared>>,
) {
    let cfg = match build_client(&identity, &static_key, &relay) {
        Ok(cfg) => cfg,
        Err(e) => {
            shared.lock().unwrap().fail(e);
            return;
        }
    };

    let listener = match TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        Err(e) => {
            shared
                .lock()
                .unwrap()
                .fail(format!("cannot bind the local proxy: {e}"));
            return;
        }
    };
    let socks = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();

    {
        let mut state = shared.lock().unwrap();
        state.tunnel = Some(TunnelSnapshot {
            relay: relay.endpoint.clone(),
            socks,
            ..Default::default()
        });
        state.note("tunnel up");
    }

    let (tx, mut rx) = mpsc::channel::<Receipt>(16);
    let counters = shared.clone();
    tokio::spawn(async move {
        while let Some(receipt) = rx.recv().await {
            if let Some(tunnel) = counters.lock().unwrap().tunnel.as_mut() {
                tunnel.sessions += 1;
                tunnel.bytes += receipt.total_bytes();
            }
        }
    });

    let _ = serve_socks_with(listener, cfg, Arc::new(policy), tx).await;
    shared.lock().unwrap().tunnel = None;
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime");
        Self {
            rt,
            shared: Arc::new(Mutex::new(Shared::default())),
            tunnel: None,
            host: None,
        }
    }

    pub fn shared(&self) -> Arc<Mutex<Shared>> {
        self.shared.clone()
    }

    /// Read the relay registry and cache it for the interface.
    pub fn refresh_relays(&self, node_url: String) {
        let shared = self.shared.clone();
        self.rt.spawn(async move {
            match fetch_relays(&node_url).await {
                Ok(relays) => {
                    let count = relays.len();
                    let mut state = shared.lock().unwrap();
                    state.relays = relays;
                    state.note(format!("{count} relays on this node"));
                }
                Err(e) => shared.lock().unwrap().fail(e),
            }
        });
    }

    /// Start the local SOCKS front end against a relay that is already known.
    ///
    /// Split from [`Engine::connect`] so the tunnel path can be exercised
    /// without an HTTP node in the loop.
    pub fn connect_to_relay(
        &mut self,
        phrase: String,
        account: String,
        relay: Relay,
        policy: ClientPolicy,
    ) {
        let (identity, static_key) = match parse_identity(&phrase, &account) {
            Ok(keys) => keys,
            Err(e) => {
                self.shared.lock().unwrap().fail(e);
                return;
            }
        };
        self.shared.lock().unwrap().address = Some(identity.address().to_string());
        let shared = self.shared.clone();
        let handle = self
            .rt
            .spawn(async move { run_tunnel(identity, static_key, relay, policy, shared).await });
        self.tunnel = Some(handle.abort_handle());
    }

    /// Discover the cheapest relay on a node, then start the front end.
    pub fn connect(
        &mut self,
        phrase: String,
        account: String,
        node_url: String,
        policy: ClientPolicy,
    ) {
        let (identity, static_key) = match parse_identity(&phrase, &account) {
            Ok(keys) => keys,
            Err(e) => {
                self.shared.lock().unwrap().fail(e);
                return;
            }
        };
        {
            let mut state = self.shared.lock().unwrap();
            state.address = Some(identity.address().to_string());
            state.note("reaching the relay registry");
        }

        let shared = self.shared.clone();
        let handle = self.rt.spawn(async move {
            let relays = match fetch_relays(&node_url).await {
                Ok(relays) => relays,
                Err(e) => {
                    shared.lock().unwrap().fail(e);
                    return;
                }
            };
            let Some(relay) = relays.iter().min_by_key(|r| r.price_per_mb).cloned() else {
                shared.lock().unwrap().fail("this node has no relays");
                return;
            };
            shared.lock().unwrap().relays = relays;
            run_tunnel(identity, static_key, relay, policy, shared.clone()).await;
        });
        self.tunnel = Some(handle.abort_handle());
    }

    pub fn disconnect(&mut self) {
        if let Some(handle) = self.tunnel.take() {
            handle.abort();
        }
        let mut state = self.shared.lock().unwrap();
        state.tunnel = None;
        state.note("tunnel down");
    }

    /// Serve other clients from this machine while the tunnel is not in use.
    pub fn start_hosting(&mut self, phrase: String, account: String, port: u16, price_per_mb: u64) {
        let (identity, static_key) = match parse_identity(&phrase, &account) {
            Ok(keys) => keys,
            Err(e) => {
                self.shared.lock().unwrap().fail(e);
                return;
            }
        };

        let shared = self.shared.clone();
        let handle = self.rt.spawn(async move {
            let listen = SocketAddr::from(([0, 0, 0, 0], port));
            let listener = match TcpListener::bind(listen).await {
                Ok(listener) => listener,
                Err(e) => {
                    shared
                        .lock()
                        .unwrap()
                        .fail(format!("cannot listen on {listen}: {e}"));
                    return;
                }
            };

            let cfg = Arc::new(RelayConfig::new(identity, static_key, price_per_mb));
            let stats = Arc::new(RelayStats::default());
            let (tx, mut rx) = mpsc::channel::<nocturne_tunnel::Settlement>(16);

            {
                let mut state = shared.lock().unwrap();
                state.host_addr = Some(listen.to_string());
                state.note("serving peers while idle");
            }

            let poll = shared.clone();
            let counters = stats.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    let snapshot = counters.snapshot();
                    if let Ok(mut state) = poll.lock() {
                        state.hosted = Some(snapshot);
                    }
                }
            });

            // Settlements stay in memory for this session; claiming them is the
            // node's job, so draining the channel keeps the relay moving.
            let settlement_shared = shared.clone();
            tokio::spawn(async move {
                while let Some(settlement) = rx.recv().await {
                    if let Some(tunnel) = settlement_shared.lock().unwrap().tunnel.as_mut() {
                        tunnel.sessions += 1;
                        tunnel.bytes += settlement.total_bytes();
                    }
                }
            });

            let _ = serve_relay(listener, cfg, stats, tx).await;
        });

        self.host = Some(handle.abort_handle());
    }

    pub fn stop_hosting(&mut self) {
        if let Some(handle) = self.host.take() {
            handle.abort();
        }
        let mut state = self.shared.lock().unwrap();
        state.hosted = None;
        state.host_addr = None;
        state.note("not serving peers");
    }
}

async fn fetch_relays(node_url: &str) -> Result<Vec<Relay>, String> {
    let url = format!("{}/v1/relays", node_url.trim_end_matches('/'));
    let response = reqwest::get(&url)
        .await
        .map_err(|e| format!("cannot reach {url}: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("{url} answered {}", response.status()));
    }
    response
        .json::<Vec<Relay>>()
        .await
        .map_err(|e| format!("relay list is malformed: {e}"))
}
