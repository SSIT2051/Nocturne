//! Durable write-ahead queue for relay claims and settlements.
//!
//! A relay must not lose a signed transaction because the node was briefly
//! unreachable. Each transaction is written to disk before submission and is
//! removed only after the node accepts it. A background retry loop drains the
//! queue, so an RPC outage delays payment instead of dropping it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use nocturne_chain::SignedTx;
use tokio::sync::Mutex;

use crate::validator;

/// A directory of signed transactions awaiting submission.
pub struct Wal {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl Wal {
    /// Open (and create) a WAL directory.
    pub fn new(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("create relay WAL {}", dir.display()))?;
        Ok(Self {
            dir,
            lock: Mutex::new(()),
        })
    }

    /// Persist a signed transaction before it is sent.
    pub async fn enqueue(&self, tx: &SignedTx) -> Result<PathBuf> {
        let _guard = self.lock.lock().await;
        let name = format!("{}.tx", hex::encode(&tx.hash()[..16]));
        let path = self.dir.join(name);
        let tmp = path.with_extension("tx.tmp");
        let bytes = bincode::serialize(tx)?;
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(path)
    }

    /// All pending transactions, oldest name first.
    pub async fn pending(&self) -> Result<Vec<(PathBuf, SignedTx)>> {
        let _guard = self.lock.lock().await;
        let mut entries = Vec::new();
        let mut dir = tokio::fs::read_dir(&self.dir).await?;
        while let Some(entry) = dir.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("tx") {
                continue;
            }
            let bytes = tokio::fs::read(&path).await?;
            if let Ok(tx) = bincode::deserialize::<SignedTx>(&bytes) {
                entries.push((path, tx));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    /// Drop a transaction after the node accepted it.
    pub async fn remove(&self, path: &Path) -> Result<()> {
        let _guard = self.lock.lock().await;
        match tokio::fs::remove_file(path).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

/// Retry every pending transaction until it is accepted or removed.
pub async fn retry_loop(
    wal: std::sync::Arc<Wal>,
    rpc: String,
    submit_lock: std::sync::Arc<Mutex<()>>,
    interval: Duration,
) {
    loop {
        match wal.pending().await {
            Ok(pending) => {
                for (path, tx) in pending {
                    let _guard = submit_lock.lock().await;
                    match validator::submit_remote_tx(&rpc, &tx).await {
                        Ok(_) => {
                            if let Err(error) = wal.remove(&path).await {
                                tracing::warn!(%error, "cannot remove a settled WAL entry");
                            } else {
                                tracing::info!(tx = %tx.label(), "WAL transaction accepted");
                            }
                        }
                        Err(error) => {
                            tracing::debug!(tx = %tx.label(), %error, "WAL retry deferred");
                            break;
                        }
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "cannot read the relay WAL"),
        }
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_chain::{Tx, TxKind};
    use nocturne_crypto::Identity;

    fn signed() -> SignedTx {
        let identity = Identity::generate();
        SignedTx::sign(
            Tx::new(
                0,
                0,
                TxKind::Transfer {
                    to: Identity::generate().address(),
                    amount: 1,
                },
            ),
            &identity,
        )
    }

    #[tokio::test]
    async fn enqueue_pending_and_remove_roundtrip() {
        let dir = std::env::temp_dir().join(format!("nocturne-wal-{}", std::process::id()));
        let wal = Wal::new(&dir).unwrap();
        let tx = signed();
        let path = wal.enqueue(&tx).await.unwrap();
        let pending = wal.pending().await.unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].1.hash(), tx.hash());
        wal.remove(&path).await.unwrap();
        assert!(wal.pending().await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
