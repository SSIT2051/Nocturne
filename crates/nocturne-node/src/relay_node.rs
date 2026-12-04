//! Relay server task.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use nocturne_chain::{SignedTx, Tx, TxKind};
use nocturne_crypto::{Identity, PaymentVoucher, StaticKey};
use nocturne_tunnel::{serve_session, Receipt, RelayConfig};
use nocturne_wire::SecureStream;
use tokio::net::TcpListener;

use crate::wal::{retry_loop, Wal};

/// Run a relay that submits claims to `rpc`.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    listen: SocketAddr,
    identity: Identity,
    static_key: StaticKey,
    price_per_mb: u64,
    rpc: String,
    require_voucher: bool,
    wal_dir: PathBuf,
    upstream: Option<nocturne_tunnel::UpstreamConfig>,
    validation_server: Option<String>,
) -> Result<()> {
    let listener = TcpListener::bind(listen).await?;
    let wal = Arc::new(Wal::new(wal_dir)?);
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
    let replay = nocturne_tunnel::relay::shared_replay();
    let settlement_lock = Arc::new(tokio::sync::Mutex::new(()));
    let submit_rpc = validation_server.unwrap_or_else(|| rpc.clone());
    tokio::spawn(retry_loop(
        wal.clone(),
        submit_rpc.clone(),
        settlement_lock.clone(),
        Duration::from_secs(15),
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
            allowed_ports: Some(nocturne_tunnel::relay::DEFAULT_ALLOWED_PORTS.to_vec()),
            require_voucher,
            max_unpaid_bytes: 6 * 1024 * 1024,
            replay: replay.clone(),
            connect_timeout: Duration::from_secs(10),
            receipt_timeout: Duration::from_secs(10),
            upstream,
        });
        let identity = identity.clone();
        let rpc = rpc.clone();
        let submit_rpc = submit_rpc.clone();
        let nonce = nonce.clone();
        let settlement_lock = settlement_lock.clone();
        let wal = wal.clone();
        tokio::spawn(async move {
            let server_config = nocturne_wire::ServerConfig {
                identity: cfg.identity.clone(),
                static_key: cfg.static_key.clone(),
            };
            let secure = {
                let mut replay = cfg.replay.lock().await;
                match SecureStream::accept(socket, &server_config, &mut replay).await {
                    Ok(secure) => secure,
                    Err(e) => {
                        tracing::debug!(%peer, error = %e, "relay handshake failed");
                        return;
                    }
                }
            };
            match serve_session(secure, &cfg).await {
                Ok(settlement) => {
                    if let Some(receipt) = &settlement.receipt {
                        tracing::info!(
                            client = %receipt.client,
                            up = receipt.bytes_up,
                            down = receipt.bytes_down,
                            amount = receipt.amount(),
                            "session closed"
                        );
                    }
                    if let Some(voucher) = settlement.voucher {
                        let channel = hex::encode(voucher.channel_id);
                        let amount = voucher.amount;
                        if let Err(e) = settle(
                            &rpc,
                            &submit_rpc,
                            &identity,
                            &nonce,
                            &settlement_lock,
                            &wal,
                            voucher,
                        )
                        .await
                        {
                            tracing::warn!(error = %e, "channel settlement failed");
                        } else {
                            tracing::info!(%channel, amount, "channel settled");
                        }
                    } else if let Some(receipt) = settlement.receipt {
                        if let Err(e) = claim(
                            &rpc,
                            &submit_rpc,
                            &identity,
                            &nonce,
                            &settlement_lock,
                            &wal,
                            receipt,
                        )
                        .await
                        {
                            tracing::warn!(error = %e, "claim submission failed");
                        }
                    }
                }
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

async fn fee_for(rpc: &str) -> u64 {
    let url = format!("{}/v1/status", rpc.trim_end_matches('/'));
    match reqwest::get(&url).await {
        Ok(response) => match response.json::<serde_json::Value>().await {
            Ok(value) => value
                .get("base_fee")
                .and_then(|fee| fee.as_u64())
                .unwrap_or(0)
                .max(1),
            Err(_) => 1,
        },
        Err(_) => 1,
    }
}

async fn claim(
    rpc: &str,
    submit_rpc: &str,
    identity: &Identity,
    nonce: &AtomicU64,
    lock: &tokio::sync::Mutex<()>,
    wal: &Wal,
    receipt: Receipt,
) -> Result<()> {
    let _guard = lock.lock().await;
    let current = nonce.fetch_add(1, Ordering::SeqCst);
    let fee = fee_for(rpc).await;
    let tx = Tx::new(current, fee, TxKind::ClaimRelay { receipt });
    let signed = SignedTx::sign(tx, identity);
    submit_or_queue(wal, submit_rpc, &signed).await
}

async fn settle(
    rpc: &str,
    submit_rpc: &str,
    identity: &Identity,
    nonce: &AtomicU64,
    lock: &tokio::sync::Mutex<()>,
    wal: &Wal,
    voucher: PaymentVoucher,
) -> Result<()> {
    let _guard = lock.lock().await;
    let current = nonce.fetch_add(1, Ordering::SeqCst);
    let fee = fee_for(rpc).await;
    let channel_id = voucher.channel_id;
    let tx = Tx::new(
        current,
        fee,
        TxKind::SettleChannel {
            channel_id,
            voucher,
        },
    );
    let signed = SignedTx::sign(tx, identity);
    submit_or_queue(wal, submit_rpc, &signed).await
}

/// Write before send; only remove the WAL entry after the node accepts it.
async fn submit_or_queue(wal: &Wal, rpc: &str, signed: &SignedTx) -> Result<()> {
    let path = wal.enqueue(signed).await?;
    match crate::validator::submit_gossip_tx(rpc, signed).await {
        Ok(_) => {
            wal.remove(&path).await?;
            Ok(())
        }
        Err(error) => {
            tracing::warn!(tx = %signed.label(), %error, "queued relay transaction for retry");
            Err(error)
        }
    }
}
