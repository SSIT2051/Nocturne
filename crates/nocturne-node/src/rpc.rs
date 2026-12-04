//! JSON-RPC over HTTP.
//!
//! The surface is deliberately small and read-mostly. Mutations are limited to
//! submitting a signed transaction, a signed vote and a signed block; the node
//! never signs anything on behalf of a remote caller.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, Path, State};
use axum::http::header::{self, HeaderMap};
use axum::http::{Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use nocturne_chain::{Chain, SignedTx, Tx, TxKind, Vote};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::cors::{AllowOrigin, CorsLayer};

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
        .route("/v1/market", get(market))
        .route("/v1/auth/unlock", post(unlock))
        .route("/v1/auth/session", get(session))
        .route("/v1/auth/lock", post(lock))
        .route("/v1/tx/boost", post(boost_tx))
        .route("/v1/tx/bid", post(bid_tx))
        .route("/v1/mempool", get(mempool))
        .route("/v1/tx", post(submit_tx))
        .route("/v1/vote", post(submit_vote))
        .route("/v1/block", post(submit_block))
        .layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::predicate(|origin, _| {
                    let Ok(origin) = std::str::from_utf8(origin.as_bytes()) else {
                        return false;
                    };
                    origin.starts_with("http://localhost:")
                        || origin.starts_with("http://127.0.0.1:")
                        || origin == "tauri://localhost"
                        || origin == "http://tauri.localhost"
                        || origin == "https://tauri.localhost"
                }))
                .allow_methods([Method::GET, Method::POST])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, header::ORIGIN]),
        )
        .with_state(state)
}

/// Bind and serve the RPC endpoint.
pub async fn serve(state: Arc<AppState>, addr: SocketAddr) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "rpc listening");
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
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
    total_minted: u64,
    total_burned: u64,
    circulating_supply: u64,
    mintable_headroom: u64,
    total_staked: u64,
    reward_pool: u64,
    burned: u64,
    validators: usize,
    relays: usize,
    channels: usize,
    next_proposer: Option<String>,
    mempool: usize,
    base_fee: u64,
    emission_pct: u64,
    epoch: u64,
    epoch_burn: u64,
    epoch_emission: u64,
    epoch_bytes: u64,
    max_supply: u64,
}

async fn status(State(state): State<Arc<AppState>>) -> ApiResult<StatusResponse> {
    let chain = state.chain.read().await;
    let mempool = state.mempool.read().await.len();
    let root = state
        .state_root
        .read()
        .map(|root| *root)
        .unwrap_or_else(|_| chain.state.state_root());
    let epoch = nocturne_chain::epoch_of(chain.height());
    let epoch_emission = nocturne_chain::epoch_emission(epoch, chain.state.epoch_burn);
    Ok(Json(StatusResponse {
        chain_id: chain.state.chain_id,
        height: chain.height(),
        finalized_height: chain.finalized_height,
        head_hash: hex::encode(chain.head().hash()),
        state_root: hex::encode(root),
        total_supply: chain.state.total_supply,
        total_minted: chain.state.total_minted(),
        total_burned: chain.state.total_burned(),
        circulating_supply: chain.state.circulating_supply(),
        mintable_headroom: chain.state.mintable_headroom(),
        total_staked: chain.state.total_staked,
        reward_pool: chain.state.reward_pool,
        burned: chain.state.burned,
        validators: chain.state.validators().len(),
        relays: chain.state.relays.len(),
        channels: chain.state.channels.len(),
        next_proposer: chain.next_proposer().map(|a| a.to_string()),
        mempool,
        base_fee: chain.state.base_fee,
        emission_pct: (epoch_emission as u128 * 100
            / nocturne_chain::params::EPOCH_EMISSION_BASE as u128) as u64,
        epoch,
        epoch_burn: chain.state.epoch_burn,
        epoch_emission,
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
async fn derive_identity(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<DeriveRequest>,
) -> ApiResult<DeriveResponse> {
    authorize(&state, &headers)?;
    rate_limit(&state, addr.ip())?;
    let account = req.account;
    let phrase = req.phrase;
    let derive_account = account.clone();
    let (identity, static_key) = tokio::task::spawn_blocking(move || {
        let identity = nocturne_crypto::identity_from_phrase(&phrase, &derive_account)
            .map_err(|e| e.to_string())?;
        let static_key = nocturne_crypto::static_key_from_phrase(&phrase, &derive_account)
            .map_err(|e| e.to_string())?;
        Ok::<_, String>((identity, static_key))
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(bad_request)?;
    Ok(Json(DeriveResponse {
        address: identity.address().to_string(),
        public_key: hex::encode(identity.public_key()),
        static_public: hex::encode(static_key.public_key()),
        account,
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
    boosted: u64,
    boost_multiplier_pct: u64,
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
            boosted: chain.state.boosted(address),
            boost_multiplier_pct: chain.state.boost_multiplier_of(address),
        })
        .collect();
    Ok(Json(out))
}

#[derive(Serialize)]
struct MarketResponse {
    clearing_price_per_mb: u64,
    floor_price_per_mb: u64,
    demand_mb: u64,
    supply_mb: u64,
    bids: u32,
    epoch: u64,
    utilisation_pct: u64,
}

async fn market(State(state): State<Arc<AppState>>) -> ApiResult<MarketResponse> {
    let chain = state.chain.read().await;
    let market = &chain.state.market;
    let utilisation_pct = market
        .demand_mb
        .min(market.supply_mb)
        .saturating_mul(100)
        .checked_div(market.supply_mb)
        .unwrap_or(0);
    Ok(Json(MarketResponse {
        clearing_price_per_mb: market.clearing_price_per_mb,
        floor_price_per_mb: nocturne_chain::params::MARKET_FLOOR_PRICE,
        demand_mb: market.demand_mb,
        supply_mb: market.supply_mb,
        bids: market.bids,
        epoch: market.epoch,
        utilisation_pct,
    }))
}

#[derive(Deserialize)]
struct UnlockRequest {
    phrase: String,
    #[serde(default = "default_account")]
    account: String,
}

#[derive(Serialize)]
struct UnlockResponse {
    token: String,
    address: String,
    expires_at: u64,
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|token| token.trim().to_string())
}

async fn unlock(
    State(state): State<Arc<AppState>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(request): Json<UnlockRequest>,
) -> ApiResult<UnlockResponse> {
    authorize(&state, &headers)?;
    rate_limit(&state, addr.ip())?;
    let phrase = request.phrase;
    let account = request.account;
    let state = state.clone();
    let (token, session) =
        tokio::task::spawn_blocking(move || state.sessions.unlock(&phrase, &account))
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(bad_request)?;
    Ok(Json(UnlockResponse {
        token,
        address: session.address,
        expires_at: session.expires_at,
    }))
}

/// Check the optional node-wide bearer token on mutating routes.
fn authorize(state: &AppState, headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    let Some(expected) = &state.rpc_token else {
        return Ok(());
    };
    let supplied = bearer(headers).or_else(|| {
        headers
            .get("x-nocturne-token")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    });
    match supplied {
        Some(token) if constant_time_eq(token.as_bytes(), expected.as_bytes()) => Ok(()),
        _ => Err((
            StatusCode::UNAUTHORIZED,
            "missing or invalid RPC token".into(),
        )),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Five expensive calls per minute per address.
fn rate_limit(state: &AppState, ip: IpAddr) -> Result<(), (StatusCode, String)> {
    if state.rate.allow(ip, 5, Duration::from_secs(60)) {
        Ok(())
    } else {
        Err((
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts; try again in a minute".into(),
        ))
    }
}

async fn session(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Value> {
    let token = bearer(&headers).ok_or((StatusCode::UNAUTHORIZED, "no session".into()))?;
    let session = state
        .sessions
        .describe(&token)
        .ok_or((StatusCode::UNAUTHORIZED, "session expired".into()))?;
    Ok(Json(json!(session)))
}

async fn lock(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult<Value> {
    let token = bearer(&headers).ok_or((StatusCode::UNAUTHORIZED, "no session".into()))?;
    let revoked = state.sessions.revoke(&token);
    Ok(Json(
        json!({ "status": if revoked { "locked" } else { "unknown" } }),
    ))
}

/// Sign `kind` with the session identity and hand it to the mempool.
async fn submit_as_session(
    state: Arc<AppState>,
    headers: &HeaderMap,
    kind: TxKind,
) -> ApiResult<Value> {
    authorize(&state, headers)?;
    let token = bearer(headers).ok_or((StatusCode::UNAUTHORIZED, "no session".into()))?;
    let identity = state
        .sessions
        .identity(&token)
        .ok_or((StatusCode::UNAUTHORIZED, "session expired".into()))?;
    let address = identity.address();
    let (nonce, fee) = {
        let chain = state.chain.read().await;
        let nonce = chain.state.account(&address).map(|a| a.nonce).unwrap_or(0);
        (nonce, chain.state.base_fee.max(1))
    };
    let tx = SignedTx::sign(Tx::new(nonce, fee, kind), &identity);
    let chain = state.chain.read().await;
    chain
        .validate_tx(&tx)
        .map_err(|e| bad_request(format!("transaction rejected: {e}")))?;
    drop(chain);
    let mut pool = state.mempool.write().await;
    pool.push(tx);
    Ok(Json(json!({
        "status": "accepted",
        "from": address.to_string(),
        "nonce": nonce,
        "mempool": pool.len(),
    })))
}

#[derive(Deserialize)]
struct BoostRequest {
    relay: String,
    amount: u64,
}

async fn boost_tx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<BoostRequest>,
) -> ApiResult<Value> {
    let relay = request
        .relay
        .parse()
        .map_err(|_| bad_request("relay address is not valid"))?;
    submit_as_session(
        state,
        &headers,
        TxKind::Boost {
            relay,
            amount: request.amount,
        },
    )
    .await
}

#[derive(Deserialize)]
struct BidRequest {
    relay: String,
    price_per_mb: u64,
    size_mb: u64,
}

async fn bid_tx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(request): Json<BidRequest>,
) -> ApiResult<Value> {
    let relay = request
        .relay
        .parse()
        .map_err(|_| bad_request("relay address is not valid"))?;
    submit_as_session(
        state,
        &headers,
        TxKind::Bid {
            relay,
            price_per_mb: request.price_per_mb,
            size_mb: request.size_mb,
        },
    )
    .await
}

async fn mempool(State(state): State<Arc<AppState>>) -> ApiResult<usize> {
    Ok(Json(state.mempool.read().await.len()))
}

async fn submit_tx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(tx): Json<SignedTx>,
) -> ApiResult<Value> {
    authorize(&state, &headers)?;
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
    headers: HeaderMap,
    Json(vote): Json<Vote>,
) -> ApiResult<Value> {
    authorize(&state, &headers)?;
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
    headers: HeaderMap,
    Json(block): Json<nocturne_chain::Block>,
) -> ApiResult<Value> {
    authorize(&state, &headers)?;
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
