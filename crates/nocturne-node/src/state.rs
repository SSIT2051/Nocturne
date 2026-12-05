//! Shared node state and on-disk persistence.

use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nocturne_chain::{Chain, SignedTx};
use nocturne_crypto::Identity;

use crate::auth::Sessions;
use crate::peer::{PeerBook, PeerManager};
use tokio::sync::RwLock;

/// Everything a running node shares between tasks.
pub struct AppState {
    /// The chain, guarded for concurrent RPC access.
    pub chain: RwLock<Chain>,
    /// Accepted but not yet proposed transactions.
    pub mempool: RwLock<Vec<SignedTx>>,
    /// Directory holding the chain file.
    pub data_dir: PathBuf,
    /// Peers to gossip with, including peers learned from discovery.
    pub peers: PeerBook,
    /// Per-peer health, backoff and latency.
    pub peer_health: PeerManager,
    /// Unlocked accounts, keyed by bearer token.
    pub sessions: Sessions,
    /// Optional bearer token required for mutating RPC calls.
    pub rpc_token: Option<String>,
    /// Token buckets for expensive (Argon2) routes.
    pub rate: RateLimiter,
    /// Cached state root, refreshed after every persisted block.
    pub state_root: std::sync::RwLock<[u8; 32]>,
    /// Process start, used by the Prometheus uptime gauge.
    pub started: Instant,
}

/// A small per-IP token bucket for expensive endpoints.
#[derive(Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
}

impl RateLimiter {
    /// Allow at most `limit` calls per `window` for `ip`.
    pub fn allow(&self, ip: IpAddr, limit: usize, window: Duration) -> bool {
        let now = Instant::now();
        let mut buckets = match self.buckets.lock() {
            Ok(buckets) => buckets,
            Err(poisoned) => poisoned.into_inner(),
        };
        let bucket = buckets.entry(ip).or_default();
        while bucket
            .front()
            .is_some_and(|at| now.duration_since(*at) > window)
        {
            bucket.pop_front();
        }
        if bucket.len() >= limit {
            return false;
        }
        bucket.push_back(now);
        true
    }
}

impl AppState {
    /// Open a node from an existing chain file.
    ///
    /// The advertised peer record is signed with `identity`.
    pub fn open_with_identity(
        data_dir: impl AsRef<Path>,
        peers: Vec<String>,
        advertise: Option<String>,
        rpc_token: Option<String>,
        identity: Option<Identity>,
    ) -> Result<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir).context("create data dir")?;
        let chain_path = data_dir.join("chain.bin");
        let chain: Chain = if chain_path.exists() {
            let bytes = std::fs::read(&chain_path).context("read chain")?;
            bincode::deserialize(&bytes).context("decode chain")?
        } else {
            anyhow::bail!("no chain in {} — run devnet first", data_dir.display());
        };
        let state_root = std::sync::RwLock::new(chain.state.state_root());
        Ok(Arc::new(Self {
            chain: RwLock::new(chain),
            mempool: RwLock::new(Vec::new()),
            data_dir,
            peers: PeerBook::with_identity(peers, advertise, identity),
            peer_health: PeerManager::default(),
            sessions: Sessions::default(),
            rpc_token,
            rate: RateLimiter::default(),
            state_root,
            started: Instant::now(),
        }))
    }

    /// Build a node around an in-memory chain (used by `devnet`).
    pub fn from_chain(
        data_dir: impl AsRef<Path>,
        chain: Chain,
        peers: Vec<String>,
        advertise: Option<String>,
        rpc_token: Option<String>,
    ) -> Result<Arc<Self>> {
        Self::from_chain_with_identity(data_dir, chain, peers, advertise, rpc_token, None)
    }

    /// Build an in-memory node that signs its advertised peer record.
    pub fn from_chain_with_identity(
        data_dir: impl AsRef<Path>,
        chain: Chain,
        peers: Vec<String>,
        advertise: Option<String>,
        rpc_token: Option<String>,
        identity: Option<Identity>,
    ) -> Result<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir).context("create data dir")?;
        let state_root = std::sync::RwLock::new(chain.state.state_root());
        Ok(Arc::new(Self {
            chain: RwLock::new(chain),
            mempool: RwLock::new(Vec::new()),
            data_dir,
            peers: PeerBook::with_identity(peers, advertise, identity),
            peer_health: PeerManager::default(),
            sessions: Sessions::default(),
            rpc_token,
            rate: RateLimiter::default(),
            state_root,
            started: Instant::now(),
        }))
    }

    /// Persist the chain to disk.
    pub async fn persist(&self) -> Result<()> {
        let chain = self.chain.read().await;
        if let Ok(mut cached) = self.state_root.write() {
            *cached = chain.state.state_root();
        }
        let bytes = bincode::serialize(&*chain)?;
        let path = self.data_dir.join("chain.bin");
        let tmp = path.with_extension("bin.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }
}
