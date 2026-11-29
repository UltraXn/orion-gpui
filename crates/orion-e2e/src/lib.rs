//! `orion-e2e` — Integration test suite and test mocks for Orion GPUI desktop client.
//!
//! Provides faithful in-memory mocks for:
//! - Voice Gateway WebSocket server (mirroring `voice_gateway.py`)
//! - Desktop HUD HTTP API server (mirroring `cogs/api.py` and `desktop_hud.py`)
//!
//! Both mocks emit the literal JSON Python produces (`json.dumps` format, Python key
//! names), never the Rust `Serialize` of the types the client deserializes.

pub mod mock_http_server;
pub mod mock_voice_gateway;
pub mod py_json;

pub use mock_http_server::{
    MockHttpConfig, MockHttpServer, PYTHON_HUD_FIXTURE, PYTHON_HUD_FIXTURE_HEARTBEAT_ALIASES,
    PYTHON_HUD_FIXTURE_NULL_SPAN,
};
pub use mock_voice_gateway::{MockVoiceGateway, MockVoiceGatewayConfig};
