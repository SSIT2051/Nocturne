//! Local SOCKS5 front end task.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::{serve_http, serve_socks, ChannelConfig, ClientConfig};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// Run the local proxy.
#[allow(clippy::too_many_arguments, dead_code)]
pub async fn run(
    listen: SocketAddr,
    relay_addr: SocketAddr,
    relay_identity: [u8; 32],
    relay_static: [u8; 32],
    identity: Identity,
    static_key: StaticKey,
) -> Result<()> {
    run_with_http(
        listen,
        None,
        relay_addr,
        relay_identity,
        relay_static,
        identity,
        static_key,
        None,
        None,
    )
    .await
}

/// Run the front end with an optional HTTP proxy listener beside the SOCKS one.
#[allow(clippy::too_many_arguments)]
pub async fn run_with_http(
    listen: SocketAddr,
    http_listen: Option<SocketAddr>,
    relay_addr: SocketAddr,
    relay_identity: [u8; 32],
    relay_static: [u8; 32],
    identity: Identity,
    static_key: StaticKey,
    price_per_mb: Option<u64>,
    channel: Option<ChannelConfig>,
) -> Result<()> {
    let listener = TcpListener::bind(listen).await?;
    tracing::info!(%listen, relay = %relay_addr, "socks5 front end listening");
    if let Some(http) = http_listen {
        let http_listener = TcpListener::bind(http).await?;
        tracing::info!(listen = %http, "http proxy listening");
        let http_cfg = Arc::new(ClientConfig {
            identity: identity.clone(),
            static_key: static_key.clone(),
            relay_static,
            relay_identity,
            relay_addr,
            handshake_timeout: Duration::from_secs(10),
            receipt_timeout: Duration::from_secs(10),
            relay_price_per_mb: price_per_mb,
            channel,
        });
        let (http_tx, mut http_rx) = mpsc::channel::<nocturne_tunnel::Receipt>(64);
        tokio::spawn(async move {
            while let Some(receipt) = http_rx.recv().await {
                tracing::info!(
                    owed = receipt.amount(),
                    "http session receipt countersigned"
                );
            }
        });
        tokio::spawn(async move {
            if let Err(e) = serve_http(http_listener, http_cfg, http_tx).await {
                tracing::error!(error = %e, "http proxy stopped");
            }
        });
    }

    let cfg = Arc::new(ClientConfig {
        identity,
        static_key,
        relay_static,
        relay_identity,
        relay_addr,
        handshake_timeout: Duration::from_secs(10),
        receipt_timeout: Duration::from_secs(10),
        relay_price_per_mb: price_per_mb,
        channel,
    });

    let (tx, mut rx) = mpsc::channel::<nocturne_tunnel::Receipt>(64);
    tokio::spawn(async move {
        while let Some(receipt) = rx.recv().await {
            tracing::info!(
                up = receipt.bytes_up,
                down = receipt.bytes_down,
                owed = receipt.amount(),
                "session receipt countersigned"
            );
        }
    });

    serve_socks(listener, cfg, tx).await?;
    Ok(())
}
