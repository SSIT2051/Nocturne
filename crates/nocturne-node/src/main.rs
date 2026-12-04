//! Nocturne command line interface.

mod auth;
mod devnet;
mod http;
mod peer;
mod relay_node;
mod rpc;
mod socks_node;
mod state;
mod validation;
mod validator;
mod wal;
mod wallet;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use nocturne_chain::{genesis, Chain, GenesisAccount, TxKind, UNITS_PER_TOKEN};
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
    /// Bootstrap a genesis chain file for a new network.
    Genesis {
        /// Directory that receives `chain.bin` (and optionally `validator.key`).
        #[arg(long, default_value = "./data/genesis")]
        out: PathBuf,
        /// Phrase that derives the first validator.
        #[arg(long, env = "NOCTURNE_PHRASE")]
        phrase: String,
        /// Account name mixed into the derivation.
        #[arg(long, default_value = "validator-1")]
        account: String,
        /// Number of validators to create. With more than one, accounts are
        /// derived as `validator-1` through `validator-N`.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..=21))]
        validators: u32,
        /// Initial liquid balance, in NOCT.
        #[arg(long, default_value = "1000")]
        balance: String,
        /// Initial validator stake, in NOCT.
        #[arg(long, default_value = "50000")]
        stake: String,
        /// Optional path for the first validator identity seed.
        #[arg(long)]
        key_out: Option<PathBuf>,
        /// Directory that receives `validator-1.key` ... `validator-N.key`.
        #[arg(long)]
        key_dir: Option<PathBuf>,
        /// Genesis timestamp. Defaults to the current time.
        #[arg(long)]
        timestamp: Option<u64>,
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
        /// Relay region: global, sg or eu.
        #[arg(long, default_value = "global")]
        region: String,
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
        /// Peer RPC base URLs to sync, gossip and discover with. One reachable
        /// seed is enough; the node asks it for `/v1/peers`.
        #[arg(long)]
        peer: Vec<String>,
        /// Public RPC URL this node advertises in `/v1/peers`.
        #[arg(long)]
        advertise: Option<String>,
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
        /// Directory for the durable claim/settlement WAL.
        #[arg(long, default_value = "./data/relay")]
        data_dir: PathBuf,
        /// Optional exit relay to forward sessions through (two-proxy path).
        #[arg(long)]
        upstream: Option<SocketAddr>,
        /// Exit relay Ed25519 identity in hex (required with --upstream).
        #[arg(long, requires = "upstream")]
        upstream_identity: Option<String>,
        /// Exit relay X25519 static key in hex (required with --upstream).
        #[arg(long, requires = "upstream")]
        upstream_static: Option<String>,
        /// Submit claims through this validation server instead of directly.
        #[arg(long)]
        validation_server: Option<String>,
    },
    /// Run a stateless transaction and voucher validation server.
    Validate {
        #[arg(long, default_value = "127.0.0.1:8600")]
        listen: SocketAddr,
        /// Forward accepted transactions to this RPC node.
        #[arg(long)]
        rpc: Option<String>,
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
        /// Relay region: global, sg or eu.
        #[arg(long, default_value = "global")]
        region: String,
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
        Command::Genesis {
            out,
            phrase,
            account,
            validators,
            balance,
            stake,
            key_out,
            key_dir,
            timestamp,
        } => {
            let balance = wallet::parse_amount(&balance)?;
            let stake = wallet::parse_amount(&stake)?;
            if stake < nocturne_chain::MIN_VALIDATOR_STAKE {
                anyhow::bail!(
                    "stake must be at least {} NOCT",
                    wallet::format_amount(nocturne_chain::MIN_VALIDATOR_STAKE)
                );
            }
            let timestamp = timestamp.unwrap_or_else(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0)
            });
            let mut identities = Vec::new();
            let mut accounts = Vec::new();
            for index in 1..=validators {
                let name = if validators == 1 {
                    account.clone()
                } else {
                    format!("validator-{index}")
                };
                let identity = nocturne_crypto::identity_from_phrase(&phrase, &name)
                    .with_context(|| format!("invalid genesis phrase for {name}"))?;
                accounts.push(GenesisAccount {
                    identity: identity.clone(),
                    balance,
                    stake,
                });
                identities.push(identity);
            }
            let (state, block) = genesis(&accounts, timestamp);
            let chain = Chain::from_genesis(state, block);
            std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            let bytes = bincode::serialize(&chain)?;
            std::fs::write(out.join("chain.bin"), bytes)?;
            if let Some(path) = key_out {
                std::fs::write(&path, identities[0].to_hex())
                    .with_context(|| format!("write {}", path.display()))?;
                println!("wrote validator key {}", path.display());
            }
            if let Some(dir) = key_dir {
                std::fs::create_dir_all(&dir)
                    .with_context(|| format!("create {}", dir.display()))?;
                for (index, identity) in identities.iter().enumerate() {
                    let path = dir.join(format!("validator-{}.key", index + 1));
                    std::fs::write(&path, identity.to_hex())
                        .with_context(|| format!("write {}", path.display()))?;
                }
                println!(
                    "wrote {} validator keys to {}",
                    identities.len(),
                    dir.display()
                );
            }
            for identity in &identities {
                println!("genesis validator {}", identity.address());
            }
            println!(
                "genesis supply {} NOCT",
                wallet::format_amount((balance + stake).saturating_mul(u64::from(validators)))
            );
            println!("genesis stake {} NOCT each", wallet::format_amount(stake));
            println!("wrote {}", out.join("chain.bin").display());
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
            region,
            rpc_token,
        } => {
            let region = nocturne_chain::Region::parse(&region)
                .ok_or_else(|| anyhow::anyhow!("region must be global, sg or eu"))?;
            devnet::run(devnet::DevnetOptions {
                rpc,
                relay,
                socks,
                http: parse_optional_addr(&http)?,
                block_time,
                data_dir,
                price_per_mb,
                escrow,
                region,
                rpc_token: effective_token(rpc_token, rpc),
            })
            .await
        }
        Command::Node {
            data_dir,
            key,
            rpc,
            peer,
            advertise,
            block_time,
            rpc_token,
        } => {
            let identity = parse_key(&key)?;
            let node = state::AppState::open_with_identity(
                &data_dir,
                peer.clone(),
                advertise,
                effective_token(rpc_token, rpc),
                Some(identity.clone()),
            )?;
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
                tokio::spawn(validator::run_discovery(
                    node.clone(),
                    Duration::from_secs(3),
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
            data_dir,
            upstream,
            upstream_identity,
            upstream_static,
            validation_server,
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
            let upstream = match upstream {
                Some(addr) => Some(nocturne_tunnel::UpstreamConfig {
                    addr,
                    identity_key: hex::decode(
                        upstream_identity.context("--upstream-identity is required")?,
                    )
                    .context("upstream identity hex")?
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("upstream identity must be 32 bytes"))?,
                    static_key: hex::decode(
                        upstream_static.context("--upstream-static is required")?,
                    )
                    .context("upstream static hex")?
                    .try_into()
                    .map_err(|_| anyhow::anyhow!("upstream static key must be 32 bytes"))?,
                }),
                None => None,
            };
            relay_node::run(
                listen,
                identity,
                static_key,
                price_per_mb,
                rpc,
                escrow,
                data_dir.join("wal"),
                upstream,
                validation_server,
            )
            .await
        }
        Command::Validate { listen, rpc } => validation::run(listen, rpc).await,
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
            region,
            static_key,
            nonce,
        } => {
            let identity = parse_key(&key)?;
            let region = nocturne_chain::Region::parse(&region)
                .ok_or_else(|| anyhow::anyhow!("region must be global, sg or eu"))?;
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
                    region,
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
