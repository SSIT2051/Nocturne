//! JSON-RPC over HTTP.
//!
//! The surface is deliberately small and read-mostly. Mutations are limited to
//! submitting a signed transaction, a signed vote and a signed block; the node
//! never signs anything on behalf of a remote caller.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use nocturne_chain::{Chain, SignedTx, Vote};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;

use crate::state::AppState;

type ApiResult<T> = Result<Json<T>, (StatusCode, String)>;

fn bad_request(message: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, message.into())
}

/// Build the router.
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/status", get(status))
        .route("/v1/blocks", get(blocks))
        .route("/v1/blocks/from/:height", get(blocks_from))
        .route("/v1/blocks/:height", get(block_at))
        .route("/v1/account/:address", get(account))
        .route("/v1/relays", get(relays))
        .route("/v1/identity/derive", post(derive_identity))
        .route("/v1/mempool", get(mempool))
        .route("/v1/tx", post(submit_tx))
        .route("/v1/vote", post(submit_vote))
        .route("/v1/block", post(submit_block))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

/// Bind and serve the RPC endpoint.
pub async fn serve(state: Arc<AppState>, addr: SocketAddr) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "rpc listening");
    axum::serve(listener, router(state)).await?;
    Ok(())
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "nocturne-node" }))
}

#[derive(Serialize)]
struct StatusResponse {
    chain_id: u32,
    height: u64,
    finalized_height: u64,
    head_hash: String,
    state_root: String,
    total_supply: u64,
    total_staked: u64,
    reward_pool: u64,
    burned: u64,
    validators: usize,
    relays: usize,
    next_proposer: Option<String>,
    mempool: usize,
    base_fee: u64,
    emission_pct: u64,
    epoch_bytes: u64,
    max_supply: u64,
}

async fn status(State(state): State<Arc<AppState>>) -> ApiResult<StatusResponse> {
    let chain = state.chain.read().await;
    let mempool = state.mempool.read().await.len();
    Ok(Json(StatusResponse {
        chain_id: chain.state.chain_id,
        height: chain.height(),
        finalized_height: chain.finalized_height,
        head_hash: hex::encode(chain.head().hash()),
        state_root: hex::encode(chain.state.state_root()),
        total_supply: chain.state.total_supply,
        total_staked: chain.state.total_staked,
        reward_pool: chain.state.reward_pool,
        burned: chain.state.burned,
        validators: chain.state.validators().len(),
        relays: chain.state.relays.len(),
        next_proposer: chain.next_proposer().map(|a| a.to_string()),
        mempool,
        base_fee: chain.state.base_fee,
        emission_pct: nocturne_chain::params::emission_pct(
            chain.state.demand_bytes(chain.height()),
        ),
        epoch_bytes: chain.state.demand_bytes(chain.height()),
        max_supply: nocturne_chain::params::MAX_SUPPLY,
    }))
}

#[derive(Deserialize)]
struct DeriveRequest {
    phrase: String,
    #[serde(default = "default_account")]
    account: String,
}

fn default_account() -> String {
    "default".into()
}

#[derive(Serialize)]
struct DeriveResponse {
    address: String,
    public_key: String,
    static_public: String,
    account: String,
}

/// Turn a passphrase into an address. No account is stored; the same phrase
/// always produces the same keys, so there is nothing to keep on a server.
async fn derive_identity(Json(req): Json<DeriveRequest>) -> ApiResult<DeriveResponse> {
    let identity = nocturne_crypto::identity_from_phrase(&req.phrase, &req.account)
        .map_err(|e| bad_request(e.to_string()))?;
    let static_key = nocturne_crypto::static_key_from_phrase(&req.phrase, &req.account)
        .map_err(|e| bad_request(e.to_string()))?;
    Ok(Json(DeriveResponse {
        address: identity.address().to_string(),
        public_key: hex::encode(identity.public_key()),
        static_public: hex::encode(static_key.public_key()),
        account: req.account,
    }))
}

#[derive(Serialize)]
struct BlockSummary {
    height: u64,
    hash: String,
    parent: String,
    timestamp: u64,
    proposer: String,
    txs: usize,
    fee_total: u64,
}

fn summarise(chain: &Chain, index: usize) -> BlockSummary {
    let block = &chain.blocks[index];
    BlockSummary {
        height: block.header.height,
        hash: hex::encode(block.hash()),
        parent: hex::encode(block.header.prev_hash),
        timestamp: block.header.timestamp,
        proposer: block.header.proposer.to_string(),
        txs: block.txs.len(),
        fee_total: block.header.fee_total,
    }
}

async fn blocks(State(state): State<Arc<AppState>>) -> ApiResult<Vec<BlockSummary>> {
    let chain = state.chain.read().await;
    let mut out: Vec<BlockSummary> = (0..chain.blocks.len())
        .map(|i| summarise(&chain, i))
        .collect();
    out.reverse();
    Ok(Json(out))
}

async fn blocks_from(
    State(state): State<Arc<AppState>>,
    Path(height): Path<u64>,
) -> ApiResult<Vec<nocturne_chain::Block>> {
    let chain = state.chain.read().await;
    let out = chain
        .blocks
        .iter()
        .filter(|b| b.header.height >= height)
        .cloned()
        .collect();
    Ok(Json(out))
}

async fn block_at(
    State(state): State<Arc<AppState>>,
    Path(height): Path<u64>,
) -> ApiResult<nocturne_chain::Block> {
    let chain = state.chain.read().await;
    chain
        .blocks
        .iter()
        .find(|b| b.header.height == height)
        .cloned()
        .map(Json)
        .ok_or_else(|| (StatusCode::NOT_FOUND, "no such block".to_string()))
}

#[derive(Serialize)]
struct AccountResponse {
    address: String,
    balance: u64,
    nonce: u64,
    stake: u64,
    unbonding: u64,
    unbonding_until: u64,
    is_validator: bool,
}

async fn account(
    State(state): State<Arc<AppState>>,
    Path(address): Path<String>,
) -> ApiResult<AccountResponse> {
    let parsed: nocturne_crypto::Address = address
        .parse()
        .map_err(|_| bad_request("invalid address"))?;
    let chain = state.chain.read().await;
    let account = chain.state.account(&parsed).cloned().unwrap_or_default();
    Ok(Json(AccountResponse {
        address: parsed.to_string(),
        balance: account.balance,
        nonce: account.nonce,
        stake: account.stake,
        unbonding: account.unbonding,
        unbonding_until: account.unbonding_until,
        is_validator: account.stake >= nocturne_chain::params::MIN_VALIDATOR_STAKE,
    }))
}

#[derive(Serialize)]
struct RelayResponse {
    address: String,
    endpoint: String,
    price_per_mb: u64,
    capacity_mbps: u32,
    identity_key: String,
    static_key: String,
    earned: u64,
    registered_at: u64,
}

async fn relays(State(state): State<Arc<AppState>>) -> ApiResult<Vec<RelayResponse>> {
    let chain = state.chain.read().await;
    let out = chain
        .state
        .relays
        .iter()
        .map(|(address, relay)| RelayResponse {
            address: address.to_string(),
            endpoint: relay.endpoint.clone(),
            price_per_mb: relay.price_per_mb,
            capacity_mbps: relay.capacity_mbps,
            identity_key: hex::encode(relay.identity_key),
            static_key: hex::encode(relay.static_key),
            earned: relay.earned,
            registered_at: relay.registered_at,
        })
        .collect();
    Ok(Json(out))
}

async fn mempool(State(state): State<Arc<AppState>>) -> ApiResult<usize> {
    Ok(Json(state.mempool.read().await.len()))
}

async fn submit_tx(
    State(state): State<Arc<AppState>>,
    Json(tx): Json<SignedTx>,
) -> ApiResult<Value> {
    let chain = state.chain.read().await;
    chain
        .validate_tx(&tx)
        .map_err(|e| bad_request(format!("transaction rejected: {e}")))?;
    drop(chain);
    let mut pool = state.mempool.write().await;
    if pool.iter().any(|existing| existing.hash() == tx.hash()) {
        return Ok(Json(json!({ "status": "duplicate" })));
    }
    pool.push(tx);
    Ok(Json(json!({ "status": "accepted", "mempool": pool.len() })))
}

async fn submit_vote(
    State(state): State<Arc<AppState>>,
    Json(vote): Json<Vote>,
) -> ApiResult<Value> {
    let mut chain = state.chain.write().await;
    match chain.add_vote(vote) {
        Ok(()) => Ok(Json(json!({
            "status": "accepted",
            "finalized_height": chain.finalized_height
        }))),
        Err(e) => Err(bad_request(format!("vote rejected: {e}"))),
    }
}

async fn submit_block(
    State(state): State<Arc<AppState>>,
    Json(block): Json<nocturne_chain::Block>,
) -> ApiResult<Value> {
    let mut chain = state.chain.write().await;
    let height = block.header.height;
    match chain.apply_block(&block) {
        Ok(()) => {
            drop(chain);
            let _ = state.persist().await;
            Ok(Json(json!({ "status": "accepted", "height": height })))
        }
        Err(nocturne_chain::ChainError::BadHeight) => Ok(Json(
            json!({ "status": "ignored", "reason": "already have" }),
        )),
        Err(e) => Err(bad_request(format!("block rejected: {e}"))),
    }
}
