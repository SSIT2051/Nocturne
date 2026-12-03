//! Shared node state and on-disk persistence.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use nocturne_chain::{Chain, SignedTx};

use crate::auth::Sessions;
use tokio::sync::RwLock;

/// Everything a running node shares between tasks.
pub struct AppState {
    /// The chain, guarded for concurrent RPC access.
    pub chain: RwLock<Chain>,
    /// Accepted but not yet proposed transactions.
    pub mempool: RwLock<Vec<SignedTx>>,
    /// Directory holding the chain file.
    pub data_dir: PathBuf,
    /// Peers to gossip with.
    pub peers: Vec<String>,
    /// Unlocked accounts, keyed by bearer token.
    pub sessions: Sessions,
}

impl AppState {
    /// Open a node from an existing chain file.
    pub fn open(data_dir: impl AsRef<Path>, peers: Vec<String>) -> Result<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir).context("create data dir")?;
        let chain_path = data_dir.join("chain.bin");
        let chain = if chain_path.exists() {
            let bytes = std::fs::read(&chain_path).context("read chain")?;
            bincode::deserialize(&bytes).context("decode chain")?
        } else {
            anyhow::bail!("no chain in {} — run devnet first", data_dir.display());
        };
        Ok(Arc::new(Self {
            chain: RwLock::new(chain),
            mempool: RwLock::new(Vec::new()),
            data_dir,
            peers,
            sessions: Sessions::default(),
        }))
    }

    /// Build a node around an in-memory chain (used by `devnet`).
    pub fn from_chain(
        data_dir: impl AsRef<Path>,
        chain: Chain,
        peers: Vec<String>,
    ) -> Result<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir).context("create data dir")?;
        Ok(Arc::new(Self {
            chain: RwLock::new(chain),
            mempool: RwLock::new(Vec::new()),
            data_dir,
            peers,
            sessions: Sessions::default(),
        }))
    }

    /// Persist the chain to disk.
    pub async fn persist(&self) -> Result<()> {
        let chain = self.chain.read().await;
        let bytes = bincode::serialize(&*chain)?;
        let path = self.data_dir.join("chain.bin");
        let tmp = path.with_extension("bin.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(())
    }
}
