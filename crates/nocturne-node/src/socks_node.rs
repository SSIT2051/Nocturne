//! Local SOCKS5 front end task.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::{serve_socks, ClientConfig};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// Run the local proxy.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    listen: SocketAddr,
    relay_addr: SocketAddr,
    relay_identity: [u8; 32],
    relay_static: [u8; 32],
    identity: Identity,
    static_key: StaticKey,
) -> Result<()> {
    let listener = TcpListener::bind(listen).await?;
    tracing::info!(%listen, relay = %relay_addr, "socks5 front end listening");

    let cfg = Arc::new(ClientConfig {
        identity,
        static_key,
        relay_static,
        relay_identity,
        relay_addr,
        handshake_timeout: Duration::from_secs(10),
        receipt_timeout: Duration::from_secs(10),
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
