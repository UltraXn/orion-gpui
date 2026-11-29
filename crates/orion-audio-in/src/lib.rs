//! PC Microphone capture engine with CPAL 0.18, 16kHz PCM downmixing and resampling,
//! PTT gating, waveform metering, and non-blocking bounded channels.
//!
//! # Architecture
//!
//! - **Device Enumeration**: [`list_input_devices`] queries available microphones cleanly
//!   without panicking on headless or mic-less environments.
//! - **DSP Processing**: [`AudioCaptureProcessor`] downmixes arbitrary multi-channel inputs
//!   (mono/stereo) and resamples arbitrary device rates (e.g. 48kHz, 44.1kHz) to exact
//!   **16000 Hz signed 16-bit little-endian mono PCM** chunks (20–40ms) using `orion-audio-dsp`.
//! - **Live Gating**: Supports real-time [`ListeningMode`] switching (`Continuous`, `PushToTalk`,
//!   `Muted`) without stream recreation. When muted or PTT released, outgoing WebSocket frames
//!   are suppressed while local mic bar telemetry is preserved (zeroed when muted).
//! - **Non-blocking Channel**: Emits `(Vec<u8> pcm16_16k, Vec<f32> waveform_bars)` over a bounded
//!   drop-oldest channel ([`audio_channel`]) ensuring audio callback threads never block.
//! - **Synthetic Testing**: [`MockAudioFeed`] allows deterministic unit testing of chunk sizing
//!   and gating without physical audio hardware.

pub mod capture;
pub mod channel;
pub mod device;
pub mod error;
pub mod mock;
pub mod mode;
pub mod processor;

pub use capture::{AudioHealthSnapshot, MicCaptureConfig, MicCaptureHandle, start_mic_capture};
pub use channel::{AudioChunk, AudioInReceiver, AudioInSender, TryRecvError, audio_channel};
pub use device::{
    AudioDeviceInfo, find_device_info, find_input_device, get_default_input_device,
    list_input_devices, select_input_device,
};
pub use error::AudioInError;
pub use mock::MockAudioFeed;
pub use mode::{AtomicListeningMode, ListeningMode, PttState};
pub use processor::{
    AudioCaptureProcessor, DEFAULT_CHUNK_DURATION_MS, DEFAULT_CHUNK_SAMPLES, DEFAULT_WAVEFORM_BARS,
    ECHO_DUCKING_MULTIPLIER,
};

/// Computes the linear RMS amplitude in `[0.0, 1.0]` from a 16kHz PCM16 LE byte slice.
#[inline]
pub fn compute_chunk_rms(pcm_bytes: &[u8]) -> f32 {
    let samples = orion_audio_dsp::bytes_le_to_f32(pcm_bytes);
    orion_audio_dsp::compute_rms(&samples)
}

/// Computes the RMS amplitude in dBFS from a 16kHz PCM16 LE byte slice.
#[inline]
pub fn compute_chunk_rms_db(pcm_bytes: &[u8]) -> f32 {
    let samples = orion_audio_dsp::bytes_le_to_f32(pcm_bytes);
    orion_audio_dsp::compute_rms_db(&samples, orion_audio_dsp::DEFAULT_DB_FLOOR)
}
