//! FIX-15 H-1 (HTTP poller): the HUD poll sends `Authorization: Bearer <DEADMAN_SECRET_KEY>`,
//! so the client refuses clear-text `http://` to any non-loopback host when a token is set.

use orion_net_http::{HttpError, HttpGatewayClient};

const SECRET: &str = "fake_http_fix15_secret";

#[test]
fn fix15_h1_http_client_refuses_bearer_over_cleartext_to_remote_host() {
    for url in [
        "http://192.0.2.10:5050",
        "http://api.example.com",
        "http://10.0.0.5:5050/",
    ] {
        match HttpGatewayClient::new(url, Some(SECRET.to_string())) {
            Err(HttpError::Request(msg)) => assert!(!msg.contains(SECRET), "{msg}"),
            other => panic!("{url}: expected Request error, got {other:?}"),
        }
    }
}

#[test]
fn fix15_h1_http_client_allows_loopback_tls_or_anonymous() {
    for url in [
        "http://127.0.0.1:5050",
        "http://localhost:5050",
        "http://[::1]:5050",
    ] {
        assert!(
            HttpGatewayClient::new(url, Some(SECRET.to_string())).is_ok(),
            "{url}"
        );
    }
    assert!(HttpGatewayClient::new("https://api.example.com", Some(SECRET.to_string())).is_ok());
    assert!(HttpGatewayClient::new("http://192.0.2.10:5050", None).is_ok());
}
