//! Control and data framing on top of a [`SecureStream`].

use bytes::Bytes;
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use nocturne_wire::SecureStream;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use crate::error::TunnelError;
use nocturne_crypto::receipt::Receipt;

/// Largest tunnel message, including the length prefix.
pub const MAX_TUNNEL_FRAME: usize = 256 * 1024;

/// Messages exchanged inside an established tunnel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TunnelFrame {
    /// Present a bearer token before asking for anything.
    ///
    /// Sent as the first frame when the relay requires authorisation. A relay
    /// that does not require it never reads this frame.
    Auth { token: String },
    /// Ask the relay to dial a destination.
    Connect { host: String, port: u16 },
    /// The relay dialled the destination.
    Ok,
    /// The relay refused.
    Error { code: u8, message: String },
    /// Tunnel payload.
    Data(Vec<u8>),
    /// The sender will not send more payload.
    Eof,
    /// The relay's bandwidth receipt.
    Receipt(Box<Receipt>),
    /// The client's countersignature.
    ReceiptAck {
        #[serde(with = "nocturne_crypto::serde64")]
        signature: [u8; 64],
    },
}

/// A framed secure stream.
pub type Channel<S> = Framed<SecureStream<S>, LengthDelimitedCodec>;

/// Wrap a secure stream in the tunnel framing.
pub fn channel<S>(secure: SecureStream<S>) -> Channel<S> {
    let mut codec = LengthDelimitedCodec::new();
    codec.set_max_frame_length(MAX_TUNNEL_FRAME);
    Framed::new(secure, codec)
}

/// Send one frame.
pub async fn send_frame<S>(
    sink: &mut SplitSink<Channel<S>, Bytes>,
    frame: &TunnelFrame,
) -> Result<(), TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let bytes = bincode::serialize(frame).map_err(|_| TunnelError::Protocol("encode frame"))?;
    sink.send(Bytes::from(bytes)).await?;
    Ok(())
}

/// Receive one frame. `None` means the peer closed the transport.
pub async fn recv_frame<S>(
    source: &mut SplitStream<Channel<S>>,
) -> Result<Option<TunnelFrame>, TunnelError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    match source.next().await {
        None => Ok(None),
        Some(Err(e)) => Err(TunnelError::Io(e)),
        Some(Ok(bytes)) => bincode::deserialize(&bytes)
            .map(Some)
            .map_err(|_| TunnelError::Protocol("decode frame")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_crypto::{Identity, StaticKey};
    use nocturne_wire::{ClientConfig, ReplayCache, ServerConfig};

    async fn connected() -> (
        (
            SplitSink<Channel<tokio::io::DuplexStream>, Bytes>,
            SplitStream<Channel<tokio::io::DuplexStream>>,
        ),
        (
            SplitSink<Channel<tokio::io::DuplexStream>, Bytes>,
            SplitStream<Channel<tokio::io::DuplexStream>>,
        ),
    ) {
        let client_id = Identity::generate();
        let client_static = StaticKey::generate();
        let relay_id = Identity::generate();
        let relay_static = StaticKey::generate();
        let (a, b) = tokio::io::duplex(128 * 1024);
        let mut replay = ReplayCache::new(600);
        let server_cfg = ServerConfig {
            identity: relay_id.clone(),
            static_key: relay_static.clone(),
        };
        let (c, s) = tokio::join!(
            SecureStream::connect(
                a,
                ClientConfig {
                    identity: client_id,
                    static_key: client_static,
                    relay_static: relay_static.public_key(),
                    relay_identity: relay_id.public_key(),
                }
            ),
            SecureStream::accept(b, &server_cfg, &mut replay)
        );
        (channel(c.unwrap()).split(), channel(s.unwrap()).split())
    }

    #[tokio::test]
    async fn frames_roundtrip() {
        let ((mut cs, mut cr), (mut ss, mut sr)) = connected().await;
        send_frame(
            &mut cs,
            &TunnelFrame::Connect {
                host: "example.com".into(),
                port: 443,
            },
        )
        .await
        .unwrap();
        match recv_frame(&mut sr).await.unwrap().unwrap() {
            TunnelFrame::Connect { host, port } => {
                assert_eq!(host, "example.com");
                assert_eq!(port, 443);
            }
            other => panic!("unexpected {other:?}"),
        }
        send_frame(&mut ss, &TunnelFrame::Ok).await.unwrap();
        assert!(matches!(
            recv_frame(&mut cr).await.unwrap().unwrap(),
            TunnelFrame::Ok
        ));
        send_frame(&mut ss, &TunnelFrame::Data(vec![1, 2, 3]))
            .await
            .unwrap();
        match recv_frame(&mut cr).await.unwrap().unwrap() {
            TunnelFrame::Data(d) => assert_eq!(d, vec![1, 2, 3]),
            other => panic!("unexpected {other:?}"),
        }
    }
}
