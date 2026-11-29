use serde::{Deserialize, Serialize};

/// Audio sample rate (Hz) for client microphone input to voice_gateway.py (PCM16 LE mono).
pub const VOICE_GATEWAY_SAMPLE_RATE_IN: u32 = 16_000;

/// Audio sample rate (Hz) for model voice output from voice_gateway.py (PCM16 LE mono).
pub const VOICE_GATEWAY_SAMPLE_RATE_OUT: u32 = 24_000;

/// Microphone listening mode in the GPUI desktop client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ListeningMode {
    #[default]
    Continuous,
    PushToTalk,
    Muted,
}

impl ListeningMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::PushToTalk => "push_to_talk",
            Self::Muted => "muted",
        }
    }
}

/// Real-time gateway connection status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ConnectionStatus {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
    Failed {
        error: String,
    },
}

impl ConnectionStatus {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected)
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Connected | Self::Connecting | Self::Reconnecting
        )
    }
}

/// Outgoing JSON command from Desktop client to `voice_gateway.py` (port 8765 `/ws/voice`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceClientCommand {
    Ping,
    Interrupt,
    Config {
        voice: String,
    },
    #[serde(other)]
    Unknown,
}

/// Incoming JSON event from `voice_gateway.py` to the Desktop client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceServerEvent {
    Status {
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        voice: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sample_rate_in: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sample_rate_out: Option<u32>,
    },
    Transcription {
        speaker: String,
        text: String,
    },
    Interrupted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    ToolCall {
        name: String,
        #[serde(default)]
        args: serde_json::Value,
        #[serde(default)]
        result: serde_json::Value,
    },
    TurnComplete,
    Pong {
        timestamp: f64,
    },
    /// Any event type this client does not know yet (e.g. `usage_metadata`).
    /// Forward-compatible: consumers should ignore it instead of failing (Q1-13).
    #[serde(other)]
    Unknown,
}

/// Local representation of a conversation transcript line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptEntry {
    #[serde(default)]
    pub id: String,
    pub speaker: String,
    pub text: String,
    #[serde(default)]
    pub timestamp: f64,
}

impl TranscriptEntry {
    pub fn new(speaker: impl Into<String>, text: impl Into<String>, timestamp: f64) -> Self {
        Self {
            id: String::new(),
            speaker: speaker.into(),
            text: text.into(),
            timestamp,
        }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }
}
