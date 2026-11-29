use thiserror::Error;

/// Errors arising from the WebSocket client connection, handshake, framing, or lifecycle.
#[derive(Debug, Error)]
pub enum WsClientError {
    #[error("Invalid URL: {0}")]
    InvalidUrl(String),

    #[error("Failed to build HTTP request: {0}")]
    HttpRequest(String),

    #[error("WebSocket connection failed: {0}")]
    ConnectionFailed(String),

    #[error("WebSocket connection refused (no server listening on port)")]
    ConnectionRefused,

    #[error("Server returned non-gateway HTTP response: {status}")]
    NonGatewayHttpResponse { status: u16 },

    #[error("WebSocket protocol error: {0}")]
    Protocol(Box<tokio_tungstenite::tungstenite::Error>),

    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Channel send error: {0}")]
    ChannelClosed(String),

    #[error("Channel buffer full (backpressure): {0}")]
    ChannelFull(String),

    #[error("Authentication failed (server closed with 4001 Unauthorized)")]
    Unauthorized,

    #[error("Client shutdown requested")]
    Shutdown,
}

impl From<tokio_tungstenite::tungstenite::Error> for WsClientError {
    fn from(err: tokio_tungstenite::tungstenite::Error) -> Self {
        match err {
            tokio_tungstenite::tungstenite::Error::Http(ref resp) => {
                let status = resp.status().as_u16();
                match status {
                    401 | 403 => Self::Unauthorized,
                    502..=504 => Self::ConnectionFailed(format!(
                        "WebSocket gateway/proxy unavailable (HTTP {status})"
                    )),
                    _ => Self::NonGatewayHttpResponse { status },
                }
            }
            tokio_tungstenite::tungstenite::Error::Io(ref io_err)
                if io_err.kind() == std::io::ErrorKind::ConnectionRefused
                    || io_err.raw_os_error() == Some(10061)
                    || io_err.raw_os_error() == Some(111) =>
            {
                Self::ConnectionRefused
            }
            other => Self::Protocol(Box::new(other)),
        }
    }
}

pub type Result<T> = std::result::Result<T, WsClientError>;
