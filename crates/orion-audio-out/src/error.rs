//! Audio output error types.

use std::fmt;

/// Errors that can occur during audio output initialization or playback.
#[derive(Debug)]
pub enum AudioOutError {
    /// No audio output device is available on the system.
    NoOutputDevice,
    /// Failed to query supported output configurations from the audio device.
    ConfigQueryFailed(String),
    /// Failed to build the audio output stream.
    StreamBuildError(String),
    /// Failed to start / play the audio stream.
    StreamPlayError(String),
    /// Error in DSP conversion or resampling.
    DspError(String),
    /// Device was disconnected during playback.
    DeviceDisconnected,
    /// Invalid configuration parameters provided.
    InvalidConfig(String),
    /// The playback ring buffer was full: only `written` samples were queued and
    /// `dropped` samples (at device rate) were discarded.
    BufferOverflow {
        /// Samples actually queued.
        written: usize,
        /// Samples discarded because the ring buffer was full.
        dropped: usize,
    },
}

impl fmt::Display for AudioOutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoOutputDevice => write!(f, "no audio output device available on system"),
            Self::ConfigQueryFailed(msg) => write!(f, "failed to query audio output config: {msg}"),
            Self::StreamBuildError(msg) => write!(f, "failed to build audio output stream: {msg}"),
            Self::StreamPlayError(msg) => write!(f, "failed to start audio output stream: {msg}"),
            Self::DspError(msg) => write!(f, "audio DSP error: {msg}"),
            Self::DeviceDisconnected => write!(f, "audio output device disconnected"),
            Self::InvalidConfig(msg) => write!(f, "invalid audio output config: {msg}"),
            Self::BufferOverflow { written, dropped } => write!(
                f,
                "playback ring buffer full: queued {written} samples, dropped {dropped}"
            ),
        }
    }
}

impl std::error::Error for AudioOutError {}
