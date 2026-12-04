//! One command local network: three validators, one relay, one SOCKS front end.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use nocturne_chain::{channel_id, genesis, Chain, GenesisAccount, Region, SignedTx, Tx, TxKind};
use nocturne_crypto::{Identity, StaticKey};
use nocturne_tunnel::ChannelConfig;

use crate::state::AppState;
use crate::{relay_node, rpc, socks_node, validator};

/// Options for the local demo network.
#[derive(Debug, Clone)]
pub struct DevnetOptions {
    /// RPC bind address.
    pub rpc: SocketAddr,
    /// Relay bind address.
    pub relay: SocketAddr,
    /// SOCKS5 bind address.
    pub socks: SocketAddr,
    /// HTTP proxy bind address. `None` disables it.
    pub http: Option<SocketAddr>,
    /// Seconds between blocks.
    pub block_time: u64,
    /// Directory for the chain file.
    pub data_dir: PathBuf,
    /// Relay price per mebibyte.
    pub price_per_mb: u64,
    /// Require escrow-backed vouchers (Tier-2 mode).
    pub escrow: bool,
    /// Relay region: Global, SG or EU.
    pub region: Region,
    /// Optional bearer token for mutating RPC calls.
    pub rpc_token: Option<String>,
}

/// Passphrase every devnet identity is derived from. Never use this anywhere
/// but a disposable local network; it is published on purpose.
pub const DEVNET_PHRASE: &str = "nocturne devnet only phrase";
/// Account name of the funded client wallet.
pub const DEVNET_CLIENT_ACCOUNT: &str = "client";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Start the local network and keep running.
pub async fn run(opts: DevnetOptions) -> Result<()> {
    let unit = nocturne_chain::UNITS_PER_TOKEN;
    // Devnet keys come from fixed phrases so a restart keeps the same funded
    // accounts; that is what makes the web unlock flow demonstrable.
    let derive = |account: &str| {
        nocturne_crypto::identity_from_phrase(DEVNET_PHRASE, account)
            .expect("devnet phrase is valid")
    };
    let v1 = derive("validator-1");
    let v2 = derive("validator-2");
    let v3 = derive("validator-3");
    let relay_identity = derive("relay");
    let relay_static = StaticKey::generate();
    let client_identity = derive("client");

    let accounts = vec![
        GenesisAccount {
            identity: v1.clone(),
            balance: 1_000 * unit,
            stake: 50_000 * unit,
        },
        GenesisAccount {
            identity: v2.clone(),
            balance: 1_000 * unit,
            stake: 50_000 * unit,
        },
        GenesisAccount {
            identity: v3.clone(),
            balance: 1_000 * unit,
            stake: 50_000 * unit,
        },
        GenesisAccount {
            identity: relay_identity.clone(),
            balance: 10_000 * unit,
            stake: 5_000 * unit,
        },
        GenesisAccount {
            identity: client_identity.clone(),
            balance: 1_000 * unit,
            stake: 0,
        },
    ];
    let (state, genesis_block) = genesis(&accounts, now());
    let chain = Chain::from_genesis(state, genesis_block);
    let node = AppState::from_chain(&opts.data_dir, chain, vec![], None, opts.rpc_token.clone())?;
    node.persist().await?;

    tokio::spawn(rpc::serve(node.clone(), opts.rpc));
    for validator_identity in [v1.clone(), v2.clone(), v3.clone()] {
        tokio::spawn(validator::run(
            node.clone(),
            validator_identity.clone(),
            Duration::from_secs(opts.block_time.max(1)),
        ));
        tokio::spawn(validator::run_voter(
            node.clone(),
            validator_identity,
            Duration::from_millis(500),
        ));
    }

    // Wait for the RPC to accept connections before registering the relay.
    let rpc_url = format!("http://{}", opts.rpc);
    wait_for_rpc(&rpc_url).await?;

    println!(
        "devnet client: phrase \"{DEVNET_PHRASE}\" account \"{DEVNET_CLIENT_ACCOUNT}\" address {}",
        client_identity.address()
    );
    register_relay(&rpc_url, &relay_identity, &relay_static, &opts).await?;
    wait_for_nonce(&rpc_url, &relay_identity, 1).await?;

    let channel = if opts.escrow {
        Some(
            open_channel(
                &rpc_url,
                &client_identity,
                &relay_identity,
                opts.price_per_mb,
                opts.region,
            )
            .await?,
        )
    } else {
        None
    };
    if let Some(channel) = &channel {
        println!("  Escrow channel   {}", hex::encode(channel.channel_id));
    }

    tokio::spawn(relay_node::run(
        opts.relay,
        relay_identity.clone(),
        relay_static.clone(),
        opts.price_per_mb,
        rpc_url.clone(),
        opts.escrow,
        opts.data_dir.join("relay-wal"),
        None,
        None,
    ));
    tokio::spawn(socks_node::run_with_http(
        opts.socks,
        opts.http,
        opts.relay,
        relay_identity.public_key(),
        relay_static.public_key(),
        client_identity.clone(),
        StaticKey::generate(),
        Some(opts.price_per_mb),
        channel,
    ));

    println!();
    println!("  Nocturne devnet is running");
    println!("  ────────────────────────────────────────────────────────────");
    println!("  RPC              http://{}", opts.rpc);
    println!("  SOCKS5 proxy     socks5://{}", opts.socks);
    if let Some(http) = opts.http {
        println!("  HTTP proxy       http://{http}");
    }
    println!("  Relay endpoint   {}", opts.relay);
    println!("  Relay address    {}", relay_identity.address());
    println!(
        "  Relay static key {}",
        hex::encode(relay_static.public_key())
    );
    println!("  Validator        {}", v1.address());
    println!("  Client           {}", client_identity.address());
    println!();
    println!(
        "  Try:  curl --socks5-hostname {} https://example.com",
        opts.socks
    );
    println!("        curl http://{}/v1/status", opts.rpc);
    println!();

    tokio::signal::ctrl_c().await?;
    tracing::info!("devnet shutting down");
    Ok(())
}

/// Open a paid channel from the devnet client to the devnet relay.
async fn open_channel(
    rpc_url: &str,
    client: &Identity,
    relay: &Identity,
    price_per_mb: u64,
    region: Region,
) -> Result<ChannelConfig> {
    let status: serde_json::Value = reqwest::get(format!("{rpc_url}/v1/status"))
        .await?
        .json()
        .await?;
    let height = status.get("height").and_then(|h| h.as_u64()).unwrap_or(0);
    let base_fee = status.get("base_fee").and_then(|f| f.as_u64()).unwrap_or(0);
    let epoch = nocturne_chain::epoch_of(height + 1);
    let deposit = 100 * nocturne_chain::UNITS_PER_TOKEN;
    let nonce = validator::remote_nonce(rpc_url, &client.address().to_string())
        .await
        .unwrap_or(0);
    let id = channel_id(client.address(), relay.address(), nonce, region, deposit);
    let tx = Tx::new(
        nonce,
        base_fee.max(1),
        TxKind::OpenChannel {
            relay: relay.address(),
            region,
            deposit,
            duration_epochs: 1,
        },
    );
    let signed = SignedTx::sign(tx, client);
    validator::submit_remote_tx(rpc_url, &signed).await?;
    wait_for_nonce(rpc_url, client, nonce + 1).await?;
    Ok(ChannelConfig {
        channel_id: id,
        price_per_mb,
        epoch,
        voucher_interval_bytes: 5 * 1_048_576,
    })
}

async fn wait_for_rpc(rpc_url: &str) -> Result<()> {
    for _ in 0..100 {
        if reqwest::get(format!("{rpc_url}/health")).await.is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!("rpc did not start")
}

async fn wait_for_nonce(rpc_url: &str, identity: &Identity, target: u64) -> Result<()> {
    for _ in 0..200 {
        let nonce = validator::remote_nonce(rpc_url, &identity.address().to_string())
            .await
            .unwrap_or(0);
        if nonce >= target {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    anyhow::bail!("relay registration was not included")
}

async fn register_relay(
    rpc_url: &str,
    relay: &Identity,
    static_key: &StaticKey,
    opts: &DevnetOptions,
) -> Result<()> {
    let tx = Tx::new(
        0,
        0,
        TxKind::RegisterRelay {
            endpoint: opts.relay.to_string(),
            price_per_mb: opts.price_per_mb,
            capacity_mbps: 1_000,
            identity_key: relay.public_key(),
            static_key: static_key.public_key(),
            region: opts.region,
        },
    );
    let signed = SignedTx::sign(tx, relay);
    validator::submit_remote_tx(rpc_url, &signed).await?;
    Ok(())
}
