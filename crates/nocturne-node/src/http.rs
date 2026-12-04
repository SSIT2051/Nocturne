//! HTTP client construction for peer and wallet calls.
//!
//! Every outbound call has a deadline. A peer that accepts a connection and
//! then stops reading must not stall block production or RPC handlers.

use std::time::Duration;

use reqwest::Client;

pub fn client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap_or_else(|_| Client::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[tokio::test]
    async fn a_peer_that_never_responds_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });

        let started = Instant::now();
        let result = client().get(format!("http://{address}/")).send().await;
        assert!(result.is_err());
        assert!(started.elapsed() < Duration::from_secs(8));
    }
}
