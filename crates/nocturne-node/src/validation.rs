//! Stateless validation server for the two-proxy topology.
//!
//! A relay can point its claim submissions here instead of at the node. The
//! server checks signatures and shapes, then forwards accepted transactions to
//! the RPC node. It holds no keys and no chain state.

use std::net::SocketAddr;

use anyhow::Result;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use nocturne_chain::SignedTx;
use nocturne_crypto::PaymentVoucher;
use serde_json::{json, Value};

#[derive(Clone)]
struct ValidationState {
    rpc: Option<String>,
}

/// Check a signed transaction without touching chain state.
pub fn check_tx(tx: &SignedTx) -> Result<String, String> {
    tx.verify()
        .map(|sender| sender.to_string())
        .map_err(|error| format!("invalid transaction signature: {error}"))
}

/// Check a client-signed voucher without touching chain state.
pub fn check_voucher(voucher: &PaymentVoucher) -> Result<(), String> {
    voucher.verify_client()
}

/// Run the validation HTTP server.
pub async fn run(listen: SocketAddr, rpc: Option<String>) -> Result<()> {
    let state = ValidationState { rpc };
    let app = Router::new()
        .route("/v1/health", axum::routing::get(|| async { "ok" }))
        .route("/v1/tx", post(validate_tx))
        .route("/v1/validate/tx", post(validate_tx))
        .route("/v1/validate/voucher", post(validate_voucher))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(listen).await?;
    tracing::info!(%listen, "validation server listening");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn validate_tx(
    State(state): State<ValidationState>,
    Json(tx): Json<SignedTx>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let sender = check_tx(&tx).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    if let Some(rpc) = &state.rpc {
        forward(rpc, &tx)
            .await
            .map_err(|error| (StatusCode::BAD_GATEWAY, error))?;
    }
    Ok(Json(json!({ "valid": true, "sender": sender })))
}

async fn forward(rpc: &str, tx: &SignedTx) -> Result<(), String> {
    // Gossip is self-authenticating: the node verifies the transaction
    // signature, so the validation server needs no RPC bearer token.
    let url = format!("{}/v1/gossip/tx", rpc.trim_end_matches('/'));
    let response = reqwest::Client::new()
        .post(&url)
        .json(tx)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(response.text().await.unwrap_or_default())
    }
}

async fn validate_voucher(
    Json(voucher): Json<PaymentVoucher>,
) -> Result<Json<Value>, (StatusCode, String)> {
    check_voucher(&voucher).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
    Ok(Json(
        json!({ "valid": true, "voucher": hex::encode(voucher.id()) }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_chain::{Tx, TxKind};
    use nocturne_crypto::Identity;

    #[test]
    fn valid_transactions_and_vouchers_pass() {
        let identity = Identity::generate();
        let tx = SignedTx::sign(
            Tx::new(
                0,
                0,
                TxKind::Transfer {
                    to: Identity::generate().address(),
                    amount: 1,
                },
            ),
            &identity,
        );
        assert_eq!(check_tx(&tx).unwrap(), identity.address().to_string());

        let relay = Identity::generate();
        let mut voucher = PaymentVoucher {
            version: nocturne_crypto::VOUCHER_VERSION,
            channel_id: [1u8; 32],
            session_id: [2u8; 32],
            epoch: 0,
            seq: 1,
            bytes_up: 1,
            bytes_down: 0,
            amount: 1_000,
            client: identity.address(),
            relay: relay.address(),
            client_pubkey: identity.public_key(),
            client_sig: [0u8; 64],
        };
        voucher.sign_client(&identity);
        check_voucher(&voucher).unwrap();
    }

    #[test]
    fn a_tampered_transaction_is_rejected() {
        let identity = Identity::generate();
        let mut tx = SignedTx::sign(
            Tx::new(
                0,
                0,
                TxKind::Transfer {
                    to: Identity::generate().address(),
                    amount: 1,
                },
            ),
            &identity,
        );
        tx.tx.kind = TxKind::Transfer {
            to: Identity::generate().address(),
            amount: 2,
        };
        assert!(check_tx(&tx).is_err());
    }
}
