//! Handshake and encrypted framing on top of any `AsyncRead + AsyncWrite`.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::ready;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::frame::{FrameCodec, MAX_PAYLOAD};
use crate::handshake::{
    accept_hello, unix_now, ClientConfig, ClientHandshake, HandshakeError, ServerConfig, Session,
    MAX_HANDSHAKE_MSG,
};
use crate::replay::ReplayCache;

/// An authenticated, encrypted stream.
///
/// Reads return plaintext; writes are sealed into frames. The wrapper is
/// deliberately thin so that callers can compose it with
/// [`tokio::io::copy_bidirectional`] or any other stream helper.
pub struct SecureStream<S> {
    inner: S,
    codec: FrameCodec,
    session: Session,
    plain: Vec<u8>,
    plain_pos: usize,
    pending: Vec<u8>,
    out: Vec<u8>,
    out_pos: usize,
    read_closed: bool,
}

impl<S> std::fmt::Debug for SecureStream<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecureStream")
            .field("session", &hex::encode(self.session.session_id))
            .field("peer", &self.session.peer_address)
            .finish_non_exhaustive()
    }
}

impl<S> SecureStream<S> {
    fn new(inner: S, session: Session) -> Self {
        Self {
            codec: session.clone().into_codec(),
            session,
            inner,
            plain: Vec::new(),
            plain_pos: 0,
            pending: Vec::new(),
            out: Vec::new(),
            out_pos: 0,
            read_closed: false,
        }
    }

    /// Metadata for the established session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The underlying transport.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }

    /// Consume the wrapper, returning the transport.
    pub fn into_inner(self) -> S {
        self.inner
    }

    /// Pull one complete frame out of the pending buffer, if available.
    fn take_frame(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.pending.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_be_bytes(self.pending[..4].try_into().expect("4 bytes")) as usize;
        if len > MAX_PAYLOAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "peer announced an oversized frame",
            ));
        }
        let total = 4 + len + nocturne_crypto::TAG_LEN;
        if self.pending.len() < total {
            return Ok(None);
        }
        let frame = self.pending[..total].to_vec();
        self.pending.drain(..total);
        Ok(Some(frame))
    }

    fn poll_write_out(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>>
    where
        S: AsyncWrite + Unpin,
    {
        while self.out_pos < self.out.len() {
            match Pin::new(&mut self.inner).poll_write(cx, &self.out[self.out_pos..]) {
                Poll::Ready(Ok(0)) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "transport closed while writing a frame",
                    )))
                }
                Poll::Ready(Ok(n)) => self.out_pos += n,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Pending => return Poll::Pending,
            }
        }
        self.out.clear();
        self.out_pos = 0;
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for SecureStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            if this.plain_pos < this.plain.len() {
                let n = (this.plain.len() - this.plain_pos).min(buf.remaining());
                buf.put_slice(&this.plain[this.plain_pos..this.plain_pos + n]);
                this.plain_pos += n;
                if this.plain_pos == this.plain.len() {
                    this.plain.clear();
                    this.plain_pos = 0;
                }
                return Poll::Ready(Ok(()));
            }
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if let Some(frame) = this.take_frame()? {
                match this.codec.open(&frame) {
                    Ok(pt) => {
                        this.plain = pt;
                        this.plain_pos = 0;
                        continue;
                    }
                    Err(e) => {
                        return Poll::Ready(Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            e.to_string(),
                        )))
                    }
                }
            }
            if this.read_closed {
                return Poll::Ready(Ok(()));
            }

            let mut tmp = [0u8; 16 * 1024];
            let mut rb = ReadBuf::new(&mut tmp);
            match Pin::new(&mut this.inner).poll_read(cx, &mut rb) {
                Poll::Ready(Ok(())) => {
                    let n = rb.filled().len();
                    if n == 0 {
                        this.read_closed = true;
                    } else {
                        this.pending.extend_from_slice(rb.filled());
                    }
                }
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for SecureStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.out_pos < this.out.len() {
            ready!(this.poll_write_out(cx))?;
        }
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let chunk_len = buf.len().min(MAX_PAYLOAD);
        this.out = this
            .codec
            .seal(&buf[..chunk_len])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        this.out_pos = 0;
        ready!(this.poll_write_out(cx))?;
        Poll::Ready(Ok(chunk_len))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_write_out(cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_write_out(cx))?;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> SecureStream<S> {
    /// Run the client handshake over `inner`.
    pub async fn connect(mut inner: S, config: ClientConfig) -> Result<Self, HandshakeError> {
        let (handshake, hello) = ClientHandshake::start(config);
        write_msg(&mut inner, &hello).await?;
        let reply = read_msg(&mut inner).await?;
        let session = handshake.finish(&reply)?;
        Ok(Self::new(inner, session))
    }

    /// Run the relay handshake over `inner`.
    pub async fn accept(
        mut inner: S,
        config: &ServerConfig,
        replay: &mut ReplayCache,
    ) -> Result<Self, HandshakeError> {
        let hello = read_msg(&mut inner).await?;
        let (reply, session) = accept_hello(&hello, config, replay, unix_now())?;
        write_msg(&mut inner, &reply).await?;
        Ok(Self::new(inner, session))
    }
}

async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, msg: &[u8]) -> io::Result<()> {
    let len = u16::try_from(msg.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "handshake message too long"))?;
    w.write_all(&len.to_be_bytes()).await?;
    w.write_all(msg).await?;
    w.flush().await
}

async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len).await?;
    let n = u16::from_be_bytes(len) as usize;
    if n > MAX_HANDSHAKE_MSG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "handshake message too long",
        ));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_crypto::{Identity, StaticKey};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Pair {
        client_id: Identity,
        client_static: StaticKey,
        relay_id: Identity,
        relay_static: StaticKey,
    }

    impl Pair {
        fn new() -> Self {
            Self {
                client_id: Identity::generate(),
                client_static: StaticKey::generate(),
                relay_id: Identity::generate(),
                relay_static: StaticKey::generate(),
            }
        }

        fn client_config(&self) -> ClientConfig {
            ClientConfig {
                identity: self.client_id.clone(),
                static_key: self.client_static.clone(),
                relay_static: self.relay_static.public_key(),
                relay_identity: self.relay_id.public_key(),
            }
        }

        fn server_config(&self) -> ServerConfig {
            ServerConfig {
                identity: self.relay_id.clone(),
                static_key: self.relay_static.clone(),
            }
        }
    }

    #[tokio::test]
    async fn handshake_and_bidirectional_traffic() {
        let pair = Pair::new();
        let (a, b) = tokio::io::duplex(256 * 1024);
        let mut replay = ReplayCache::new(600);
        let server_cfg = pair.server_config();
        let (client, server) = tokio::join!(
            SecureStream::connect(a, pair.client_config()),
            SecureStream::accept(b, &server_cfg, &mut replay)
        );
        let mut client = client.expect("client handshake");
        let mut server = server.expect("server handshake");

        client.write_all(b"hello relay").await.unwrap();
        client.flush().await.unwrap();
        let mut buf = [0u8; 64];
        let n = server.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"hello relay");

        server.write_all(b"hello client").await.unwrap();
        server.flush().await.unwrap();
        let n = client.read(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"hello client");

        assert_eq!(client.session().peer_identity, pair.relay_id.public_key());
        assert_eq!(server.session().peer_address, pair.client_id.address());
    }

    #[tokio::test]
    async fn large_payload_is_chunked_and_intact() {
        let pair = Pair::new();
        let (a, b) = tokio::io::duplex(4 * 1024 * 1024);
        let mut replay = ReplayCache::new(600);
        let server_cfg = pair.server_config();
        let (client, server) = tokio::join!(
            SecureStream::connect(a, pair.client_config()),
            SecureStream::accept(b, &server_cfg, &mut replay)
        );
        let mut client = client.unwrap();
        let mut server = server.unwrap();

        let payload: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
        let expected = payload.clone();
        let writer = tokio::spawn(async move {
            client.write_all(&payload).await.unwrap();
            client.flush().await.unwrap();
            client
        });
        let mut received = Vec::new();
        let mut buf = [0u8; 8192];
        while received.len() < expected.len() {
            let n = server.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            received.extend_from_slice(&buf[..n]);
        }
        writer.await.unwrap();
        assert_eq!(received, expected);
    }

    #[tokio::test]
    async fn wrong_pinned_relay_fails() {
        let pair = Pair::new();
        let impostor = Pair::new();
        let (a, b) = tokio::io::duplex(64 * 1024);
        let mut replay = ReplayCache::new(600);
        let mut cfg = pair.client_config();
        cfg.relay_identity = impostor.relay_id.public_key();
        let server_cfg = pair.server_config();
        let (client, server) = tokio::join!(
            SecureStream::connect(a, cfg),
            SecureStream::accept(b, &server_cfg, &mut replay)
        );
        assert!(client.is_err());
        assert!(server.is_ok());
    }
}
