pub mod client;
pub mod config;
pub mod error;

pub use client::{OrionWsAudioReceiver, OrionWsClient, OrionWsClientHandle, connect};
pub use config::{OrionWsConfig, apply_jitter, mask_raw_token, sanitize_url_for_logging};
pub use error::{Result, WsClientError};

// Re-export wire types from orion_protocol for ergonomics
pub use orion_protocol::{ConnectionStatus, VoiceClientCommand, VoiceServerEvent};
