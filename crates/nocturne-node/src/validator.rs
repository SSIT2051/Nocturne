//! Block production, voting and peer sync.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use nocturne_chain::{Block, Vote};
use nocturne_crypto::Identity;
use serde::Deserialize;
use serde_json::json;

use crate::state::AppState;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Run the proposer loop forever.
pub async fn run(state: Arc<AppState>, identity: Identity, block_time: Duration) {
    let mut ticker = tokio::time::interval(block_time);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        if let Err(e) = tick(&state, &identity).await {
            tracing::warn!(error = %e, "block production tick failed");
        }
    }
}

async fn tick(state: &Arc<AppState>, identity: &Identity) -> Result<()> {
    let address = identity.address();
    let (block, vote) = {
        let mut chain = state.chain.write().await;
        if chain.next_proposer() != Some(address) {
            return Ok(());
        }

        let txs = {
            let mut pool = state.mempool.write().await;
            let mut accepted = Vec::new();
            for tx in pool.drain(..) {
                if chain.validate_tx(&tx).is_ok() {
                    accepted.push(tx);
                }
            }
            accepted.truncate(nocturne_chain::params::MAX_BLOCK_TXS);
            accepted
        };

        let timestamp = unix_now().max(chain.head().header.timestamp + 1);
        let block = chain.propose_block(identity, txs, timestamp)?;
        chain.apply_block(&block)?;
        let vote = Vote::new(block.header.height, block.hash(), identity);
        let _ = chain.add_vote(vote.clone());
        (block, vote)
    };

    tracing::info!(
        height = block.header.height,
        txs = block.txs.len(),
        hash = %hex::encode(&block.hash()[..8]),
        "produced block"
    );
    let _ = state.persist().await;
    broadcast(state, &block, &vote).await;
    Ok(())
}

async fn broadcast(state: &Arc<AppState>, block: &Block, vote: &Vote) {
    let peers = state.peers.snapshot().await;
    if peers.is_empty() {
        return;
    }
    let client = reqwest::Client::new();
    for peer in state.peer_health.due(&peers) {
        let block_url = format!("{}/v1/block", peer.trim_end_matches('/'));
        let started = Instant::now();
        match client.post(&block_url).json(block).send().await {
            Ok(_) => state.peer_health.success(&peer, started.elapsed()),
            Err(e) => {
                state.peer_health.failure(&peer);
                tracing::debug!(peer, error = %e, "block broadcast failed");
            }
        }
        let vote_url = format!("{}/v1/vote", peer.trim_end_matches('/'));
        let started = Instant::now();
        match client.post(&vote_url).json(vote).send().await {
            Ok(_) => state.peer_health.success(&peer, started.elapsed()),
            Err(e) => {
                state.peer_health.failure(&peer);
                tracing::debug!(peer, error = %e, "vote broadcast failed");
            }
        }
    }
}

/// Vote on new head blocks forever.
///
/// A validator that only voted for blocks it proposed would never reach the two
/// thirds threshold, so every validator runs this loop independently of the
/// proposer loop.
pub async fn run_voter(state: Arc<AppState>, identity: Identity, interval: Duration) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let vote = {
            let mut chain = state.chain.write().await;
            let height = chain.height();
            if height <= chain.finalized_height
                || chain.votes.contains_key(&(height, identity.address()))
            {
                continue;
            }
            let vote = Vote::new(height, chain.head().hash(), &identity);
            if chain.add_vote(vote.clone()).is_err() {
                continue;
            }
            vote
        };
        let peers = state.peers.snapshot().await;
        for peer in state.peer_health.due(&peers) {
            let url = format!("{}/v1/vote", peer.trim_end_matches('/'));
            let started = Instant::now();
            match reqwest::Client::new().post(&url).json(&vote).send().await {
                Ok(_) => state.peer_health.success(&peer, started.elapsed()),
                Err(error) => {
                    state.peer_health.failure(&peer);
                    tracing::debug!(peer, %error, "vote gossip failed");
                }
            }
        }
    }
}

/// Pull blocks from configured peers forever.
pub async fn run_sync(state: Arc<AppState>, interval: Duration) {
    let client = reqwest::Client::new();
    let mut ticker = tokio::time::interval(interval);
    loop {
        ticker.tick().await;
        let peers = state.peers.snapshot().await;
        for peer in state.peer_health.due(&peers) {
            let next = state.chain.read().await.height() + 1;
            let url = format!("{}/v1/blocks/from/{}", peer.trim_end_matches('/'), next);
            let started = Instant::now();
            let response = match client.get(&url).send().await {
                Ok(response) => response,
                Err(error) => {
                    state.peer_health.failure(&peer);
                    tracing::debug!(peer, %error, "block sync request failed");
                    continue;
                }
            };
            let blocks: Vec<Block> = match response.json().await {
                Ok(blocks) => {
                    state.peer_health.success(&peer, started.elapsed());
                    blocks
                }
                Err(error) => {
                    state.peer_health.failure(&peer);
                    tracing::debug!(peer, %error, "block sync response was invalid");
                    continue;
                }
            };
            for block in blocks {
                let mut chain = state.chain.write().await;
                match chain.apply_block(&block) {
                    Ok(()) => {
                        drop(chain);
                        let _ = state.persist().await;
                        tracing::info!(height = block.header.height, peer, "synced block");
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct PeersResponse {
    peers: Vec<String>,
    #[serde(default)]
    records: Vec<crate::peer::PeerRecord>,
}

/// Ask peers for their peer lists and merge new URLs into the peer book.
///
/// A node only needs one reachable seed. That seed returns its advertised URL
/// and the peers it knows, so the new node can join the rest of the network
/// without a static list of every operator.
pub async fn run_discovery(state: Arc<AppState>, interval: Duration) {
    let client = reqwest::Client::new();
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let peers = state.peers.snapshot().await;
        for peer in state.peer_health.due(&peers) {
            let url = format!("{}/v1/peers", peer.trim_end_matches('/'));
            let started = Instant::now();
            match client.get(&url).send().await {
                Ok(response) => match response.json::<PeersResponse>().await {
                    Ok(body) => {
                        state.peer_health.success(&peer, started.elapsed());
                        let (added, rejected) = state.peers.add_records(body.records).await;
                        if added > 0 || rejected > 0 {
                            tracing::info!(peer, added, rejected, "discovered peers");
                        }
                        if body.peers.is_empty() && added == 0 {
                            tracing::debug!(peer, "peer discovery returned no signed records");
                        }
                    }
                    Err(error) => {
                        state.peer_health.failure(&peer);
                        tracing::debug!(peer, %error, "peer discovery response was invalid");
                    }
                },
                Err(error) => {
                    state.peer_health.failure(&peer);
                    tracing::debug!(peer, %error, "peer discovery request failed");
                }
            }
        }
    }
}

/// Fetch the current account nonce from a remote node.
pub async fn remote_nonce(rpc: &str, address: &str) -> Result<u64> {
    let url = format!("{}/v1/account/{}", rpc.trim_end_matches('/'), address);
    let value: serde_json::Value = reqwest::get(&url).await?.json().await?;
    Ok(value.get("nonce").and_then(|n| n.as_u64()).unwrap_or(0))
}

/// Submit a signed transaction to a remote node's gossip route.
///
/// Gossip is self-authenticating, so this works when the node has an RPC bearer
/// token and the relay does not share it.
pub async fn submit_gossip_tx(
    rpc: &str,
    tx: &nocturne_chain::SignedTx,
) -> Result<serde_json::Value> {
    let url = format!("{}/v1/gossip/tx", rpc.trim_end_matches('/'));
    let response = reqwest::Client::new().post(&url).json(tx).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("transaction rejected ({status}): {body}");
    }
    Ok(response.json().await.unwrap_or_else(|_| json!({})))
}

/// Submit a signed transaction to a remote node.
pub async fn submit_remote_tx(
    rpc: &str,
    tx: &nocturne_chain::SignedTx,
) -> Result<serde_json::Value> {
    let url = format!("{}/v1/tx", rpc.trim_end_matches('/'));
    let response = reqwest::Client::new().post(&url).json(tx).send().await?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("transaction rejected ({status}): {body}");
    }
    Ok(response.json().await.unwrap_or_else(|_| json!({})))
}
