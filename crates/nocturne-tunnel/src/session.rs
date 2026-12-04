//! One tunnelled connection, independent of how the application asked for it.
//!
//! SOCKS5 and HTTP `CONNECT` differ only in the handshake in front of the
//! tunnel, so both build a [`Session`] and then pump bytes through it.
//!
//! The client keeps its own byte counters. A relay receipt or payment voucher
//! that disagrees with those counters is refused, which is what stops a
//! malicious relay from inflating a bill. In paid (escrow) mode the client also
//! signs a cumulative voucher every few megabytes, so a dropped connection only
//! loses the last interval rather than the whole session.

use bytes::Bytes;
use futures::stream::{SplitSink, SplitStream};
use futures::StreamExt;
use nocturne_crypto::receipt::Receipt;
use nocturne_crypto::{expected_amount, Address, Identity, PaymentVoucher, VOUCHER_VERSION};
use nocturne_wire::SecureStream;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::client::{ChannelConfig, ClientConfig};
use crate::error::TunnelError;
use crate::frame::{channel, recv_frame, send_frame, Channel, TunnelFrame};

/// Default voucher interval: 5 MiB.
pub const DEFAULT_VOUCHER_INTERVAL: u64 = 5 * 1_048_576;

/// An open tunnel to a destination, through the relay.
pub struct Session<S> {
    sink: SplitSink<Channel<S>, Bytes>,
    source: SplitStream<Channel<S>>,
    client: Address,
    relay: Address,
    identity: Identity,
    receipt_timeout: std::time::Duration,
    session_id: [u8; 16],
    expected_price: Option<u64>,
    channel: Option<ChannelConfig>,
    bytes_up: u64,
    bytes_down: u64,
    voucher_seq: u64,
    last_voucher_bytes: u64,
}

impl Session<TcpStream> {
    /// Handshake with the relay and ask it for `host:port`.
    pub async fn open(
        cfg: &ClientConfig,
        relay: TcpStream,
        host: &str,
        port: u16,
    ) -> Result<Session<TcpStream>, TunnelError> {
        let secure = timeout(
            cfg.handshake_timeout,
            SecureStream::connect(relay, cfg.wire_config()),
        )
        .await
        .map_err(|_| TunnelError::Timeout)??;

        let session_id = secure.session().session_id;
        let relay_address = secure.session().peer_address;
        let (mut sink, mut source) = channel(secure).split();
        send_frame(
            &mut sink,
            &TunnelFrame::Connect {
                host: host.to_string(),
                port,
            },
        )
        .await?;

        match recv_frame(&mut source).await? {
            Some(TunnelFrame::Ok) => {}
            Some(TunnelFrame::Error { message, .. }) => return Err(TunnelError::Rejected(message)),
            Some(_) => return Err(TunnelError::Protocol("expected a connect reply")),
            None => return Err(TunnelError::Protocol("relay closed during connect")),
        }

        Ok(Session {
            sink,
            source,
            client: cfg.identity.address(),
            relay: relay_address,
            identity: cfg.identity.clone(),
            receipt_timeout: cfg.receipt_timeout,
            session_id,
            expected_price: cfg.relay_price_per_mb,
            channel: cfg.channel,
            bytes_up: 0,
            bytes_down: 0,
            voucher_seq: 0,
            last_voucher_bytes: 0,
        })
    }
}

impl<S> Session<S>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    /// Bytes the application sent into the tunnel.
    pub fn bytes_up(&self) -> u64 {
        self.bytes_up
    }

    /// Bytes the application received from the tunnel.
    pub fn bytes_down(&self) -> u64 {
        self.bytes_down
    }

    /// Copy bytes both ways until the connection closes, then collect the
    /// countersigned receipt.
    pub async fn pump<R, W>(
        mut self,
        app: &mut R,
        out: &mut W,
    ) -> Result<Option<Receipt>, TunnelError>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut buf = vec![0u8; 16 * 1024];
        let mut app_open = true;
        let mut relay_open = true;
        let mut relay_gone = false;

        while app_open || relay_open {
            tokio::select! {
                read = app.read(&mut buf), if app_open => {
                    let n = read?;
                    if n == 0 {
                        app_open = false;
                        send_frame(&mut self.sink, &TunnelFrame::Eof).await?;
                    } else {
                        self.bytes_up = self.bytes_up.saturating_add(n as u64);
                        send_frame(&mut self.sink, &TunnelFrame::Data(buf[..n].to_vec())).await?;
                    }
                }
                frame = recv_frame(&mut self.source), if relay_open => {
                    match frame? {
                        Some(TunnelFrame::Data(data)) => {
                            self.bytes_down = self.bytes_down.saturating_add(data.len() as u64);
                            out.write_all(&data).await?;
                        }
                        Some(TunnelFrame::Eof) => {
                            relay_open = false;
                            out.shutdown().await?;
                        }
                        Some(TunnelFrame::VoucherAck(ack)) => {
                            ack.verify_relay().map_err(TunnelError::Voucher)?;
                        }
                        None => {
                            relay_open = false;
                            relay_gone = true;
                        }
                        Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                    }
                }
            }
            self.send_voucher(false).await?;
        }
        let _ = out.shutdown().await;

        if relay_gone {
            return Ok(None);
        }

        // Flush the final cumulative voucher before the receipt exchange, so a
        // relay can settle everything it carried even if the client vanishes.
        self.send_voucher(true).await?;

        match timeout(self.receipt_timeout, recv_frame(&mut self.source)).await {
            Ok(Ok(Some(TunnelFrame::Receipt(receipt)))) => {
                let mut receipt = *receipt;
                receipt.verify_relay().map_err(TunnelError::Receipt)?;
                if receipt.client != self.client {
                    return Err(TunnelError::Receipt(
                        "receipt is addressed to a different client".into(),
                    ));
                }
                self.check_receipt(&receipt)?;
                receipt.client_sig = self.identity.sign_bytes(&receipt.signing_message());
                receipt.verify_client().map_err(TunnelError::Receipt)?;
                send_frame(
                    &mut self.sink,
                    &TunnelFrame::ReceiptAck {
                        signature: receipt.client_sig,
                    },
                )
                .await?;
                Ok(Some(receipt))
            }
            _ => Ok(None),
        }
    }

    fn check_receipt(&self, receipt: &Receipt) -> Result<(), TunnelError> {
        if receipt.session_id != self.session_id {
            return Err(TunnelError::Receipt(
                "receipt names a different session".into(),
            ));
        }
        if let Some(price) = self.expected_price {
            if receipt.price_per_mb != price {
                return Err(TunnelError::Receipt(format!(
                    "receipt bills {} per MiB but the registry pinned {}",
                    receipt.price_per_mb, price
                )));
            }
        }
        if !within_tolerance(receipt.bytes_up, self.bytes_up)
            || !within_tolerance(receipt.bytes_down, self.bytes_down)
        {
            return Err(TunnelError::Receipt(format!(
                "relay billed {} up / {} down but the client counted {} / {}",
                receipt.bytes_up, receipt.bytes_down, self.bytes_up, self.bytes_down
            )));
        }
        Ok(())
    }

    async fn send_voucher(&mut self, force: bool) -> Result<(), TunnelError> {
        let Some(channel) = self.channel else {
            return Ok(());
        };
        let total = self.bytes_up.saturating_add(self.bytes_down);
        let interval = channel.voucher_interval_bytes.max(1);
        if total == 0 {
            return Ok(());
        }
        if !force && total.saturating_sub(self.last_voucher_bytes) < interval {
            return Ok(());
        }

        self.voucher_seq = self.voucher_seq.saturating_add(1);
        let mut voucher = PaymentVoucher {
            version: VOUCHER_VERSION,
            channel_id: channel.channel_id,
            session_id: self.session_id,
            epoch: channel.epoch,
            seq: self.voucher_seq,
            bytes_up: self.bytes_up,
            bytes_down: self.bytes_down,
            amount: expected_amount(total, channel.price_per_mb),
            client: self.client,
            relay: self.relay,
            client_pubkey: self.identity.public_key(),
            client_sig: [0u8; 64],
        };
        voucher.sign_client(&self.identity);
        send_frame(&mut self.sink, &TunnelFrame::Voucher(Box::new(voucher))).await?;
        self.last_voucher_bytes = total;
        Ok(())
    }
}

/// Whether a relay's counter is close enough to the client's own counter.
///
/// A small absolute allowance covers bytes that were in flight when the
/// connection closed; the 2% relative allowance covers long sessions.
fn within_tolerance(billed: u64, local: u64) -> bool {
    let tolerance = (local / 50).max(64 * 1024);
    billed.abs_diff(local) <= tolerance
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerance_allows_in_flight_bytes_but_not_inflation() {
        assert!(within_tolerance(1_000_000, 1_000_000));
        assert!(within_tolerance(1_000_000 + 20_000, 1_000_000));
        assert!(!within_tolerance(1_500_000, 1_000_000));
        assert!(within_tolerance(64 * 1024, 0));
        assert!(!within_tolerance(10 * 1_048_576, 1_048_576));
    }
}
