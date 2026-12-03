//! Relay server task.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use nocturne_chain::{SignedTx, Tx, TxKind};
use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::{serve_session, Receipt, RelayConfig};
use nocturne_wire::{ReplayCache, SecureStream};
use tokio::net::TcpListener;

/// Run a relay that submits claims to `rpc`.
pub async fn run(
    listen: SocketAddr,
    identity: Identity,
    static_key: StaticKey,
    price_per_mb: u64,
    rpc: String,
) -> Result<()> {
    let listener = TcpListener::bind(listen).await?;
    tracing::info!(
        %listen,
        address = %identity.address(),
        price_per_mb,
        "relay listening"
    );

    // The claim window is defined in chain epochs, not wall clock days, so the
    // epoch stamped on a receipt has to come from the node's height.
    let epoch = Arc::new(AtomicU64::new(chain_epoch(&rpc).await));
    {
        let epoch = epoch.clone();
        let rpc = rpc.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                epoch.store(chain_epoch(&rpc).await, Ordering::SeqCst);
            }
        });
    }

    let nonce = Arc::new(AtomicU64::new(
        crate::validator::remote_nonce(&rpc, &identity.address().to_string())
            .await
            .unwrap_or(0),
    ));

    loop {
        let (socket, peer) = listener.accept().await?;
        let cfg = Arc::new(RelayConfig {
            identity: identity.clone(),
            static_key: static_key.clone(),
            price_per_mb,
            epoch: epoch.load(Ordering::SeqCst),
            allow_private_targets: false,
            max_session_bytes: 0,
            connect_timeout: Duration::from_secs(10),
            receipt_timeout: Duration::from_secs(10),
        });
        let identity = identity.clone();
        let rpc = rpc.clone();
        let nonce = nonce.clone();
        tokio::spawn(async move {
            let mut replay = ReplayCache::new(600);
            let server_config = nocturne_wire::ServerConfig {
                identity: cfg.identity.clone(),
                static_key: cfg.static_key.clone(),
            };
            let secure = match SecureStream::accept(socket, &server_config, &mut replay).await {
                Ok(secure) => secure,
                Err(e) => {
                    tracing::debug!(%peer, error = %e, "relay handshake failed");
                    return;
                }
            };
            match serve_session(secure, &cfg).await {
                Ok(Some(receipt)) => {
                    tracing::info!(
                        client = %receipt.client,
                        up = receipt.bytes_up,
                        down = receipt.bytes_down,
                        amount = receipt.amount(),
                        "session closed"
                    );
                    if let Err(e) = claim(&rpc, &identity, &nonce, receipt).await {
                        tracing::warn!(error = %e, "claim submission failed");
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::debug!(%peer, error = %e, "session ended with error"),
            }
        });
    }
}

/// Fetch the node's current epoch.
async fn chain_epoch(rpc: &str) -> u64 {
    let url = format!("{}/v1/status", rpc.trim_end_matches('/'));
    match reqwest::get(&url).await {
        Ok(response) => match response.json::<serde_json::Value>().await {
            Ok(value) => value
                .get("height")
                .and_then(|h| h.as_u64())
                .map(nocturne_chain::epoch_of)
                .unwrap_or(0),
            Err(_) => 0,
        },
        Err(_) => 0,
    }
}

async fn claim(rpc: &str, identity: &Identity, nonce: &AtomicU64, receipt: Receipt) -> Result<()> {
    let current = nonce.load(Ordering::SeqCst);
    let tx = Tx::new(current, 0, TxKind::ClaimRelay { receipt });
    let signed = SignedTx::sign(tx, identity);
    crate::validator::submit_remote_tx(rpc, &signed).await?;
    nonce.fetch_add(1, Ordering::SeqCst);
    Ok(())
}
