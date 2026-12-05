//! One tunnelled connection, independent of how the application asked for it.
//!
//! SOCKS5 and HTTP `CONNECT` differ only in the handshake in front of the
//! tunnel, so both build a [`Session`] and then pump bytes through it.

use bytes::Bytes;
use futures::stream::{SplitSink, SplitStream};
use futures::StreamExt;
use nocturne_crypto::receipt::Receipt;
use nocturne_crypto::{Address, Identity};
use nocturne_wire::SecureStream;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::client::ClientConfig;
use crate::error::TunnelError;
use crate::frame::{channel, recv_frame, send_frame, Channel, TunnelFrame};

/// An open tunnel to a destination, through the relay.
pub struct Session<S> {
    sink: SplitSink<Channel<S>, Bytes>,
    source: SplitStream<Channel<S>>,
    client: Address,
    identity: Identity,
    receipt_timeout: std::time::Duration,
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

        let (mut sink, mut source) = channel(secure).split();
        if let Some(token) = cfg.token.as_deref() {
            send_frame(
                &mut sink,
                &TunnelFrame::Auth {
                    token: token.to_string(),
                },
            )
            .await?;
        }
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
            identity: cfg.identity.clone(),
            receipt_timeout: cfg.receipt_timeout,
        })
    }
}

impl<S> Session<S>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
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
                        send_frame(&mut self.sink, &TunnelFrame::Data(buf[..n].to_vec())).await?;
                    }
                }
                frame = recv_frame(&mut self.source), if relay_open => {
                    match frame? {
                        Some(TunnelFrame::Data(data)) => out.write_all(&data).await?,
                        Some(TunnelFrame::Eof) => {
                            relay_open = false;
                            out.shutdown().await?;
                        }
                        None => {
                            relay_open = false;
                            relay_gone = true;
                        }
                        Some(_) => return Err(TunnelError::Protocol("unexpected frame in data phase")),
                    }
                }
            }
        }
        let _ = out.shutdown().await;

        if relay_gone {
            return Ok(None);
        }

        match timeout(self.receipt_timeout, recv_frame(&mut self.source)).await {
            Ok(Ok(Some(TunnelFrame::Receipt(receipt)))) => {
                let mut receipt = *receipt;
                receipt.verify_relay().map_err(TunnelError::Receipt)?;
                if receipt.client != self.client {
                    return Err(TunnelError::Receipt(
                        "receipt is addressed to a different client".into(),
                    ));
                }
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
}
