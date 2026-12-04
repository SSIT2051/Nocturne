//! Wallet helpers for the CLI.

use anyhow::{bail, Context, Result};
use nocturne_chain::{SignedTx, Tx, TxKind, UNITS_PER_TOKEN};
use nocturne_crypto::{Address, Identity};
use serde_json::Value;

/// Parse a decimal token amount such as `1.5` into base units.
pub fn parse_amount(input: &str) -> Result<u64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("empty amount");
    }
    if trimmed.starts_with('-') {
        bail!("amount must be positive");
    }
    let (whole, fraction) = match trimmed.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (trimmed, ""),
    };
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().context("invalid whole part")?
    };
    if fraction.len() > 8 {
        bail!("at most 8 decimal places are supported");
    }
    let mut padded = fraction.to_string();
    while padded.len() < 8 {
        padded.push('0');
    }
    let fraction: u64 = if padded.is_empty() {
        0
    } else {
        padded.parse().context("invalid fractional part")?
    };
    whole
        .checked_mul(UNITS_PER_TOKEN)
        .and_then(|w| w.checked_add(fraction))
        .context("amount overflows")
}

/// Format base units as a decimal token amount.
pub fn format_amount(units: u64) -> String {
    let whole = units / UNITS_PER_TOKEN;
    let fraction = units % UNITS_PER_TOKEN;
    if fraction == 0 {
        format!("{whole}")
    } else {
        let text = format!("{whole}.{fraction:08}");
        text.trim_end_matches('0').to_string()
    }
}

/// Fetch an account document from the node.
pub async fn fetch_account(rpc: &str, address: &Address) -> Result<Value> {
    let url = format!("{}/v1/account/{}", rpc.trim_end_matches('/'), address);
    let response = reqwest::get(&url).await?;
    if !response.status().is_success() {
        bail!("account lookup failed: {}", response.status());
    }
    Ok(response.json().await?)
}

/// Print a human readable balance summary.
pub async fn print_balance(rpc: &str, address: &Address) -> Result<()> {
    let account = fetch_account(rpc, address).await?;
    println!("address          {address}");
    println!(
        "balance          {} NOCT",
        format_amount(account["balance"].as_u64().unwrap_or(0))
    );
    println!(
        "stake            {} NOCT",
        format_amount(account["stake"].as_u64().unwrap_or(0))
    );
    println!(
        "unbonding        {} NOCT",
        format_amount(account["unbonding"].as_u64().unwrap_or(0))
    );
    println!(
        "nonce            {}",
        account["nonce"].as_u64().unwrap_or(0)
    );
    println!(
        "validator        {}",
        account["is_validator"].as_bool().unwrap_or(false)
    );
    Ok(())
}

/// Current base fee, or zero when the node is unreachable.
pub async fn fetch_base_fee(rpc: &str) -> u64 {
    let url = format!("{}/v1/status", rpc.trim_end_matches('/'));
    match reqwest::get(&url).await {
        Ok(response) => match response.json::<Value>().await {
            Ok(value) => value
                .get("base_fee")
                .and_then(|fee| fee.as_u64())
                .unwrap_or(0),
            Err(_) => 0,
        },
        Err(_) => 0,
    }
}

/// Build, sign and submit a transaction.
pub async fn send(
    rpc: &str,
    identity: &Identity,
    kind: TxKind,
    fee: u64,
    nonce: Option<u64>,
) -> Result<SignedTx> {
    let fee = fee.max(fetch_base_fee(rpc).await);
    let nonce = match nonce {
        Some(nonce) => nonce,
        None => {
            let account = fetch_account(rpc, &identity.address()).await?;
            account["nonce"].as_u64().unwrap_or(0)
        }
    };
    let signed = SignedTx::sign(Tx::new(nonce, fee, kind), identity);
    let url = format!("{}/v1/tx", rpc.trim_end_matches('/'));
    let response = reqwest::Client::new()
        .post(&url)
        .json(&signed)
        .send()
        .await?;
    if !response.status().is_success() {
        let body = response.text().await.unwrap_or_default();
        bail!("transaction rejected: {body}");
    }
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whole_and_fractional_amounts() {
        assert_eq!(parse_amount("1").unwrap(), UNITS_PER_TOKEN);
        assert_eq!(parse_amount("1.5").unwrap(), 150_000_000);
        assert_eq!(parse_amount("0.00000001").unwrap(), 1);
        assert_eq!(parse_amount(".5").unwrap(), 50_000_000);
    }

    #[test]
    fn rejects_malformed_amounts() {
        assert!(parse_amount("").is_err());
        assert!(parse_amount("-1").is_err());
        assert!(parse_amount("1.123456789").is_err());
        assert!(parse_amount("abc").is_err());
    }

    #[test]
    fn formats_without_trailing_zeros() {
        assert_eq!(format_amount(UNITS_PER_TOKEN), "1");
        assert_eq!(format_amount(150_000_000), "1.5");
        assert_eq!(format_amount(1), "0.00000001");
    }
}
