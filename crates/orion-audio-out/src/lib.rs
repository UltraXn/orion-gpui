//! Low-latency PC speaker playback engine with instantaneous barge-in flush for Orion GPUI.
//!
//! Features:
//! - Ingestion of 24000 Hz signed 16-bit PCM mono bytes from Gemini Live / `voice_gateway.py`.
//! - Lock-free playback ring buffer (`AudioRingBuffer`): SPSC with `flush()` from any thread,
//!   wait-free on the real-time audio thread.
//! - Streaming cubic/linear resampling from 24000 Hz to target device rate (48000, 44100, etc.).
//! - Replicating mono across all device output channels (e.g. stereo Left/Right).
//! - Instantaneous `<10ms` `flush()` method for barge-in / `{"type": "interrupted"}` events.
//! - Clean `0.0` silence on buffer underrun without clicks, crackles, or panics.
//! - Real-time output waveform bar extraction (`[0.0, 1.0]`) and `is_playing()` status.

pub mod converter;
pub mod device;
pub mod engine;
pub mod error;
pub mod ring_buffer;

pub use converter::PlaybackConverter;
pub use device::{AudioOutputDeviceInfo, list_output_devices};
pub use engine::{
    AudioOutputConfig, AudioOutputEngine, MIN_RING_BUFFER_SECONDS, PreparedRebind, RebindHandles,
};
pub use error::AudioOutError;
pub use ring_buffer::{AudioRingBuffer, DEFAULT_RING_BUFFER_CAPACITY};
