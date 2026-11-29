//! Typed errors for PC audio input capture.

use thiserror::Error;

/// Errors that can occur during audio input enumeration and stream capture.
#[derive(Debug, Error)]
pub enum AudioInError {
    #[error("no default audio input device found")]
    NoDefaultDevice,

    #[error("audio input device not found: {0}")]
    DeviceNotFound(String),

    #[error("failed to query devices from audio host: {0}")]
    DevicesError(String),

    #[error("failed to query device description or name: {0}")]
    DeviceDescriptionError(String),

    #[error("failed to query default input configuration: {0}")]
    DefaultConfigError(String),

    #[error("failed to build input stream: {0}")]
    BuildStreamError(String),

    #[error("failed to play/start audio stream: {0}")]
    PlayStreamError(String),

    #[error("failed to pause audio stream: {0}")]
    PauseStreamError(String),

    #[error("audio channel receiver closed")]
    ChannelClosed,

    #[error("audio DSP error: {0}")]
    DspError(#[from] orion_audio_dsp::DspError),
}
