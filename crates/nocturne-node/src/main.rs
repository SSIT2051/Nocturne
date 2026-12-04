//! Nocturne command line interface.

mod auth;
mod devnet;
mod relay_node;
mod rpc;
mod socks_node;
mod state;
mod validator;
mod wallet;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use nocturne_chain::{TxKind, UNITS_PER_TOKEN};
use nocturne_crypto::{Address, Identity, StaticKey};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "nocturne",
    version,
    about = "Nocturne: private relayed internet access that pays relays in NOCT"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate an identity and static key pair.
    Keygen {
        /// Write the identity to this file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Derive from this passphrase instead of generating randomness.
        #[arg(long, env = "NOCTURNE_PHRASE")]
        phrase: Option<String>,
        /// Account name mixed into the derivation. Lets one phrase hold
        /// several identities.
        #[arg(long, default_value = "default")]
        account: String,
    },
    /// Run a complete local network: validators, relay and SOCKS proxy.
    Devnet {
        #[arg(long, default_value = "127.0.0.1:8545")]
        rpc: SocketAddr,
        #[arg(long, default_value = "127.0.0.1:9000")]
        relay: SocketAddr,
        #[arg(long, default_value = "127.0.0.1:1080")]
        socks: SocketAddr,
        /// HTTP proxy bind address. Pass `none` to disable.
        #[arg(long, default_value = "127.0.0.1:8080")]
        http: String,
        #[arg(long, default_value_t = 2)]
        block_time: u64,
        #[arg(long, default_value = "./data/devnet")]
        data_dir: PathBuf,
        #[arg(long, default_value_t = 1_000)]
        price_per_mb: u64,
        /// Require escrow-backed payment vouchers for every tunnel.
        #[arg(long)]
        escrow: bool,
        /// Bearer token required for mutating RPC calls.
        #[arg(long, env = "NOCTURNE_RPC_TOKEN")]
        rpc_token: Option<String>,
    },
    /// Run a chain node (RPC plus validator loop).
    Node {
        #[arg(long, default_value = "./data/node")]
        data_dir: PathBuf,
        /// Validator identity seed in hex.
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        #[arg(long, default_value = "127.0.0.1:8545")]
        rpc: SocketAddr,
        /// Peer RPC base URLs to sync and gossip with.
        #[arg(long)]
        peer: Vec<String>,
        #[arg(long, default_value_t = nocturne_chain::params::TARGET_BLOCK_TIME_SECS)]
        block_time: u64,
        /// Bearer token required for mutating RPC calls.
        #[arg(long, env = "NOCTURNE_RPC_TOKEN")]
        rpc_token: Option<String>,
    },
    /// Run an exit relay.
    Relay {
        #[arg(long, default_value = "0.0.0.0:9000")]
        listen: SocketAddr,
        /// Relay identity seed in hex.
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        /// Relay static key seed in hex. Generated if omitted.
        #[arg(long, env = "NOCTURNE_STATIC_KEY")]
        static_key: Option<String>,
        #[arg(long, default_value_t = 1_000)]
        price_per_mb: u64,
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        /// Require escrow-backed payment vouchers (Tier-2 mode).
        #[arg(long)]
        escrow: bool,
    },
    /// Run the local SOCKS5 front end.
    Socks {
        #[arg(long, default_value = "127.0.0.1:1080")]
        listen: SocketAddr,
        /// Also serve an HTTP proxy here. Pass `none` to disable.
        #[arg(long, default_value = "127.0.0.1:8080")]
        http_listen: String,
        #[arg(long)]
        relay: SocketAddr,
        /// Relay Ed25519 public key in hex (pinned).
        #[arg(long)]
        relay_identity: String,
        /// Relay X25519 static public key in hex (pinned).
        #[arg(long)]
        relay_static: String,
        /// Client identity seed in hex. Generated if omitted.
        #[arg(long, env = "NOCTURNE_KEY")]
        key: Option<String>,
    },
    /// Wallet commands against a running node.
    Wallet {
        #[command(subcommand)]
        command: WalletCommand,
    },
}

#[derive(Subcommand)]
enum WalletCommand {
    /// Show balances for an address.
    Balance {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        #[arg(long)]
        address: String,
    },
    /// Transfer tokens.
    Transfer {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        #[arg(long)]
        to: String,
        /// Amount in NOCT, e.g. `12.5`.
        #[arg(long)]
        amount: String,
        #[arg(long, default_value_t = 0)]
        fee: u64,
        #[arg(long)]
        nonce: Option<u64>,
    },
    /// Stake tokens.
    Stake {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        #[arg(long)]
        amount: String,
        #[arg(long, default_value_t = 0)]
        fee: u64,
        #[arg(long)]
        nonce: Option<u64>,
    },
    /// Register or update a relay.
    RegisterRelay {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        #[arg(long)]
        endpoint: String,
        #[arg(long, default_value_t = 1_000)]
        price_per_mb: u64,
        #[arg(long, default_value_t = 100)]
        capacity_mbps: u32,
        /// Relay X25519 static key seed in hex. Generated if omitted.
        #[arg(long, env = "NOCTURNE_STATIC_KEY")]
        static_key: Option<String>,
        #[arg(long)]
        nonce: Option<u64>,
    },
    /// Submit a countersigned receipt as a claim.
    Claim {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
        #[arg(long, env = "NOCTURNE_KEY")]
        key: String,
        #[arg(long)]
        receipt: PathBuf,
        #[arg(long)]
        nonce: Option<u64>,
    },
    /// Show chain status.
    Info {
        #[arg(long, default_value = "http://127.0.0.1:8545")]
        rpc: String,
    },
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

fn parse_address(input: &str) -> Result<Address> {
    input.parse().context("invalid address")
}

/// Parse a bind address, treating `none` (or an empty string) as disabled.
fn parse_optional_addr(input: &str) -> Result<Option<SocketAddr>> {
    if input.eq_ignore_ascii_case("none") || input.is_empty() {
        return Ok(None);
    }
    Ok(Some(input.parse().context("invalid listen address")?))
}

fn parse_key(input: &str) -> Result<Identity> {
    Identity::from_hex(input).context("invalid identity key")
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();
    match Cli::parse().command {
        Command::Keygen {
            out,
            phrase,
            account,
        } => {
            let (identity, static_key) = match phrase {
                Some(phrase) => {
                    let identity = nocturne_crypto::identity_from_phrase(&phrase, &account)
                        .context("invalid passphrase")?;
                    let static_key = nocturne_crypto::static_key_from_phrase(&phrase, &account)
                        .context("invalid passphrase")?;
                    eprintln!("derived identity for account \"{account}\"");
                    (identity, static_key)
                }
                None => (Identity::generate(), StaticKey::generate()),
            };
            let text = format!(
                "identity={}\nstatic_key={}\naddress={}\nstatic_public={}\n",
                identity.to_hex(),
                hex::encode(static_key.to_bytes()),
                identity.address(),
                hex::encode(static_key.public_key())
            );
            match out {
                Some(path) => {
                    std::fs::write(&path, &text)
                        .with_context(|| format!("write {}", path.display()))?;
                    println!("wrote {}", path.display());
                    println!("address {}", identity.address());
                }
                None => print!("{text}"),
            }
            Ok(())
        }
        Command::Devnet {
            rpc,
            relay,
            socks,
            http,
            block_time,
            data_dir,
            price_per_mb,
            escrow,
            rpc_token,
        } => {
            devnet::run(devnet::DevnetOptions {
                rpc,
                relay,
                socks,
                http: parse_optional_addr(&http)?,
                block_time,
                data_dir,
                price_per_mb,
                escrow,
                rpc_token: effective_token(rpc_token, rpc),
            })
            .await
        }
        Command::Node {
            data_dir,
            key,
            rpc,
            peer,
            block_time,
            rpc_token,
        } => {
            let identity = parse_key(&key)?;
            let node =
                state::AppState::open(&data_dir, peer.clone(), effective_token(rpc_token, rpc))?;
            tracing::info!(
                address = %identity.address(),
                height = node.chain.read().await.height(),
                "node starting"
            );
            if !peer.is_empty() {
                tokio::spawn(validator::run_sync(
                    node.clone(),
                    Duration::from_millis(1_500),
                ));
            }
            tokio::spawn(validator::run(
                node.clone(),
                identity.clone(),
                Duration::from_secs(block_time.max(1)),
            ));
            tokio::spawn(validator::run_voter(
                node.clone(),
                identity.clone(),
                Duration::from_millis(500),
            ));
            rpc::serve(node, rpc).await
        }
        Command::Relay {
            listen,
            key,
            static_key,
            price_per_mb,
            rpc,
            escrow,
        } => {
            let identity = parse_key(&key)?;
            let static_key = match static_key {
                Some(seed) => StaticKey::from_bytes(
                    hex::decode(seed)
                        .context("static key hex")?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("static key must be 32 bytes"))?,
                ),
                None => StaticKey::generate(),
            };
            relay_node::run(listen, identity, static_key, price_per_mb, rpc, escrow).await
        }
        Command::Socks {
            listen,
            http_listen,
            relay,
            relay_identity,
            relay_static,
            key,
        } => {
            let identity = match key {
                Some(key) => parse_key(&key)?,
                None => Identity::generate(),
            };
            let relay_identity: [u8; 32] = hex::decode(relay_identity)
                .context("relay identity hex")?
                .try_into()
                .map_err(|_| anyhow::anyhow!("relay identity must be 32 bytes"))?;
            let relay_static: [u8; 32] = hex::decode(relay_static)
                .context("relay static hex")?
                .try_into()
                .map_err(|_| anyhow::anyhow!("relay static key must be 32 bytes"))?;
            socks_node::run_with_http(
                listen,
                parse_optional_addr(&http_listen)?,
                relay,
                relay_identity,
                relay_static,
                identity,
                StaticKey::generate(),
                None,
                None,
            )
            .await
        }
        Command::Wallet { command } => run_wallet(command).await,
    }
}

/// Require a bearer token when the RPC is exposed beyond loopback.
fn effective_token(token: Option<String>, rpc: SocketAddr) -> Option<String> {
    if token.is_some() {
        return token;
    }
    if rpc.ip().is_loopback() {
        return None;
    }
    let token = hex::encode(Identity::generate().to_seed());
    eprintln!(
        "warning: RPC is bound to {rpc}; mutating calls require Authorization: Bearer {token}"
    );
    Some(token)
}

async fn run_wallet(command: WalletCommand) -> Result<()> {
    match command {
        WalletCommand::Balance { rpc, address } => {
            wallet::print_balance(&rpc, &parse_address(&address)?).await
        }
        WalletCommand::Transfer {
            rpc,
            key,
            to,
            amount,
            fee,
            nonce,
        } => {
            let identity = parse_key(&key)?;
            let to = parse_address(&to)?;
            let amount = wallet::parse_amount(&amount)?;
            wallet::send(&rpc, &identity, TxKind::Transfer { to, amount }, fee, nonce).await?;
            println!(
                "submitted transfer of {} NOCT to {to}",
                wallet::format_amount(amount)
            );
            Ok(())
        }
        WalletCommand::Stake {
            rpc,
            key,
            amount,
            fee,
            nonce,
        } => {
            let identity = parse_key(&key)?;
            let amount = wallet::parse_amount(&amount)?;
            wallet::send(&rpc, &identity, TxKind::Stake { amount }, fee, nonce).await?;
            println!("submitted stake of {} NOCT", wallet::format_amount(amount));
            Ok(())
        }
        WalletCommand::RegisterRelay {
            rpc,
            key,
            endpoint,
            price_per_mb,
            capacity_mbps,
            static_key,
            nonce,
        } => {
            let identity = parse_key(&key)?;
            let static_key = match static_key {
                Some(seed) => StaticKey::from_bytes(
                    hex::decode(seed)
                        .context("static key hex")?
                        .try_into()
                        .map_err(|_| anyhow::anyhow!("static key must be 32 bytes"))?,
                ),
                None => StaticKey::generate(),
            };
            wallet::send(
                &rpc,
                &identity,
                TxKind::RegisterRelay {
                    endpoint,
                    price_per_mb,
                    capacity_mbps,
                    identity_key: identity.public_key(),
                    static_key: static_key.public_key(),
                    region: nocturne_chain::Region::Global,
                },
                0,
                nonce,
            )
            .await?;
            println!(
                "relay static public key {}",
                hex::encode(static_key.public_key())
            );
            println!("relay registration submitted");
            Ok(())
        }
        WalletCommand::Claim {
            rpc,
            key,
            receipt,
            nonce,
        } => {
            let identity = parse_key(&key)?;
            let text = std::fs::read_to_string(&receipt)
                .with_context(|| format!("read {}", receipt.display()))?;
            let receipt: nocturne_tunnel::Receipt =
                serde_json::from_str(&text).context("parse receipt")?;
            println!("claiming {} NOCT", wallet::format_amount(receipt.amount()));
            wallet::send(&rpc, &identity, TxKind::ClaimRelay { receipt }, 0, nonce).await?;
            Ok(())
        }
        WalletCommand::Info { rpc } => {
            let status: serde_json::Value =
                reqwest::get(format!("{}/v1/status", rpc.trim_end_matches('/')))
                    .await?
                    .json()
                    .await?;
            println!("{status:#}");
            println!("(amounts are in base units; 1 NOCT = {UNITS_PER_TOKEN} units)");
            Ok(())
        }
    }
}
