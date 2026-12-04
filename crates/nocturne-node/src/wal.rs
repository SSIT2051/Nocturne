//! Durable write-ahead queue for relay claims and settlements.
//!
//! A relay must not lose a signed transaction because the node was briefly
//! unreachable. Each transaction is written to disk before submission and is
//! removed only after the node accepts it. A background retry loop drains the
//! queue, so an RPC outage delays payment instead of dropping it.

use std::sync::Arc;
use std::time::Duration;

use nocturne_chain::SignedTx;
use tokio::sync::Mutex;

use crate::validator;

/// A directory of signed transactions awaiting submission.
pub type Wal = nocturne_wal::DurableQueue<SignedTx>;

/// Retry every pending transaction until it is accepted or removed.
pub async fn retry_loop(
    wal: Arc<Wal>,
    rpc: String,
    submit_lock: Arc<Mutex<()>>,
    interval: Duration,
) {
    loop {
        match wal.pending().await {
            Ok(pending) => {
                for (path, tx) in pending {
                    let _guard = submit_lock.lock().await;
                    match validator::submit_gossip_tx(&rpc, &tx).await {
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
