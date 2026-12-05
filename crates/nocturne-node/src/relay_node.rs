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
    require_token: bool,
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
            authorize: if require_token {
                Some(Arc::new(RpcVerifier { rpc: rpc.clone() }))
            } else {
                None
            },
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
/// Asks the node whether a token may use this relay.
///
/// Deliberately a plain HTTP/1.1 GET over a `TcpStream`: the relay already
/// talks to the node on loopback, and pulling a client stack into the data
/// path for one request per session is not worth it. The call blocks the
/// calling task for at most 1.5 s; that is one handshake, not one packet.
#[derive(Debug)]
struct RpcVerifier {
    rpc: String,
}

impl nocturne_tunnel::relay::TokenVerifier for RpcVerifier {
    fn verify(&self, token: &str) -> bool {
        self.check(token, None)
    }

    fn verify_for(&self, token: &str, peer: [u8; 32]) -> bool {
        self.check(token, Some(peer))
    }
}

impl RpcVerifier {
    fn check(&self, token: &str, peer: Option<[u8; 32]>) -> bool {
        use std::io::{Read, Write};

        let query = peer
            .map(|peer| {
                format!(
                    "?address={}",
                    nocturne_crypto::Address::from_public_key(&peer)
                )
            })
            .unwrap_or_default();
        let url = format!("{}/v1/auth/check{query}", self.rpc.trim_end_matches('/'));
        let Some(rest) = url.strip_prefix("http://") else {
            return false;
        };
        let (hostport, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let addr = if hostport.contains(':') {
            hostport.to_string()
        } else {
            format!("{hostport}:80")
        };
        let Ok(mut stream) = std::net::TcpStream::connect(&addr) else {
            return false;
        };
        let timeout = Some(Duration::from_millis(1500));
        let _ = stream.set_read_timeout(timeout);
        let _ = stream.set_write_timeout(timeout);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {hostport}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(request.as_bytes()).is_err() {
            return false;
        }
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        match response.split("\r\n\r\n").nth(1) {
            Some(body) => body.contains("\"authorized\":true"),
            None => false,
        }
    }
}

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
