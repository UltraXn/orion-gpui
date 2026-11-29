use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use cpal::Stream;
use cpal::traits::{DeviceTrait, StreamTrait};
use tracing::{info, warn};

use crate::channel::{AudioInReceiver, AudioInSender, audio_channel};
use crate::device::{AudioDeviceInfo, find_input_device};
use crate::error::AudioInError;
use crate::mode::{AtomicListeningMode, ListeningMode, PttState};
use crate::processor::{
    AudioCaptureProcessor, DEFAULT_CHUNK_DURATION_MS, DEFAULT_CHUNK_SAMPLES, DEFAULT_WAVEFORM_BARS,
};

/// Configuration for starting microphone capture.
#[derive(Debug, Clone)]
pub struct MicCaptureConfig {
    /// Optional specific input device name or ID substring.
    /// If `None`, selects the system default input device.
    pub device_name: Option<String>,
    /// Frame duration in milliseconds (default 20ms = 320 samples @ 16kHz).
    pub chunk_duration_ms: u32,
    /// Number of waveform visualization bars (default 32).
    pub num_waveform_bars: usize,
    /// Channel buffer capacity in chunks (default 64 chunks ~ 1.28s).
    pub channel_capacity: usize,
    /// Initial listening mode (`Continuous`, `PushToTalk`, `Muted`).
    pub initial_mode: ListeningMode,
    /// Initial PTT active state.
    pub initial_ptt_active: bool,
    /// Optional existing PTT state holder. If provided, overrides `initial_ptt_active`.
    pub ptt_state: Option<PttState>,
}

impl Default for MicCaptureConfig {
    fn default() -> Self {
        Self {
            device_name: None,
            chunk_duration_ms: DEFAULT_CHUNK_DURATION_MS,
            num_waveform_bars: DEFAULT_WAVEFORM_BARS,
            channel_capacity: 64,
            initial_mode: ListeningMode::Continuous,
            initial_ptt_active: false,
            ptt_state: None,
        }
    }
}

impl MicCaptureConfig {
    /// Sets an explicit device name or ID.
    pub fn with_device_name(mut self, name: impl Into<String>) -> Self {
        self.device_name = Some(name.into());
        self
    }

    /// Sets the chunk duration in milliseconds (e.g. 20, 30, or 40 ms).
    pub fn with_chunk_duration_ms(mut self, ms: u32) -> Self {
        self.chunk_duration_ms = ms;
        self
    }

    /// Sets the number of waveform visualization bars.
    pub fn with_waveform_bars(mut self, bars: usize) -> Self {
        self.num_waveform_bars = bars;
        self
    }

    /// Sets the bounded channel capacity.
    pub fn with_channel_capacity(mut self, capacity: usize) -> Self {
        self.channel_capacity = capacity;
        self
    }

    /// Sets the initial listening mode.
    pub fn with_listening_mode(mut self, mode: ListeningMode) -> Self {
        self.initial_mode = mode;
        self
    }

    /// Attaches a shared PTT state handle.
    pub fn with_ptt_state(mut self, ptt: impl Into<PttState>) -> Self {
        let ptt_state = ptt.into();
        self.initial_ptt_active = ptt_state.is_active();
        self.ptt_state = Some(ptt_state);
        self
    }
}

/// Snapshot of live microphone capture health and clipping telemetry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioHealthSnapshot {
    pub device_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub has_error: bool,
    pub dropped_chunks: u64,
    pub clipping_samples: u64,
}

/// Active microphone capture session handle.
pub struct MicCaptureHandle {
    stream: Option<Stream>,
    receiver: Option<AudioInReceiver>,
    sender: AudioInSender,
    mode: Arc<AtomicListeningMode>,
    ptt_active: Arc<AtomicBool>,
    rms_atomic: Arc<AtomicU32>,
    rms_db_atomic: Arc<AtomicU32>,
    mic_gain_bits: Arc<AtomicU32>,
    echo_ducking_active: Arc<AtomicBool>,
    clipping_samples: Arc<AtomicU64>,
    stream_error: Arc<AtomicBool>,
    device_info: AudioDeviceInfo,
    device_sample_rate: u32,
    device_channels: u16,
}

impl MicCaptureHandle {
    /// Changes the listening mode on the fly (`Continuous`, `PushToTalk`, `Muted`)
    /// without interrupting or tearing down the CPAL stream.
    pub fn set_listening_mode(&self, mode: ListeningMode) {
        self.mode.store(mode, Ordering::Relaxed);
    }

    /// Returns the current listening mode.
    pub fn listening_mode(&self) -> ListeningMode {
        self.mode.load(Ordering::Relaxed)
    }

    /// Sets the push-to-talk active state (`true` = key pressed, `false` = key released).
    ///
    /// When PTT is released, outgoing WebSocket frames are suppressed while local
    /// mic bar telemetry is preserved.
    pub fn set_ptt_active(&self, active: bool) {
        self.ptt_active.store(active, Ordering::Relaxed);
    }

    /// Returns whether PTT is currently active.
    pub fn is_ptt_active(&self) -> bool {
        self.ptt_active.load(Ordering::Relaxed)
    }

    /// Returns a reference to the shared atomic PTT flag.
    pub fn ptt_atomic(&self) -> Arc<AtomicBool> {
        self.ptt_active.clone()
    }

    /// Returns a reference to the shared atomic listening mode.
    pub fn mode_atomic(&self) -> Arc<AtomicListeningMode> {
        self.mode.clone()
    }

    /// Returns the most recent linear RMS volume level in `[0.0, 1.0]`.
    pub fn current_rms(&self) -> f32 {
        f32::from_bits(self.rms_atomic.load(Ordering::Relaxed))
    }

    /// Returns the most recent RMS volume level in dBFS.
    pub fn current_rms_db(&self) -> f32 {
        f32::from_bits(self.rms_db_atomic.load(Ordering::Relaxed))
    }

    /// Returns the total number of audio chunks dropped due to queue backpressure.
    pub fn dropped_chunks(&self) -> u64 {
        self.sender.dropped_chunks()
    }

    /// Returns `true` once cpal has reported a stream error (e.g. the microphone was
    /// unplugged). Stays set; recreate the capture to recover.
    pub fn has_stream_error(&self) -> bool {
        self.stream_error.load(Ordering::Relaxed)
    }

    /// Sets the lock-free microphone input gain (`0.0..=2.0`, non-finite falls back to `1.0`).
    pub fn set_gain(&self, gain: f32) {
        let clean = if gain.is_finite() {
            gain.clamp(0.0, 2.0)
        } else {
            1.0
        };
        self.mic_gain_bits.store(clean.to_bits(), Ordering::Relaxed);
    }

    /// Returns the current microphone input gain (`0.0..=2.0`).
    pub fn gain(&self) -> f32 {
        f32::from_bits(self.mic_gain_bits.load(Ordering::Relaxed))
    }

    /// Enables or disables echo ducking (`ECHO_DUCKING_MULTIPLIER`).
    pub fn set_echo_ducking_active(&self, active: bool) {
        self.echo_ducking_active.store(active, Ordering::Relaxed);
    }

    /// Returns whether echo ducking is currently active.
    pub fn is_echo_ducking_active(&self) -> bool {
        self.echo_ducking_active.load(Ordering::Relaxed)
    }

    /// Returns the cumulative count of mono samples whose post-gain magnitude reached `>= 0.99`.
    pub fn clipping_samples(&self) -> u64 {
        self.clipping_samples.load(Ordering::Relaxed)
    }

    /// Returns a point-in-time snapshot of microphone device health and clipping counters.
    pub fn health_snapshot(&self) -> AudioHealthSnapshot {
        AudioHealthSnapshot {
            device_name: self.device_info.name.clone(),
            sample_rate: self.device_sample_rate,
            channels: self.device_channels,
            has_error: self.has_stream_error(),
            dropped_chunks: self.dropped_chunks(),
            clipping_samples: self.clipping_samples(),
        }
    }

    /// Creates an in-memory mock capture handle paired with its processor for headless tests.
    pub fn new_mock(sample_rate: u32, channels: u16) -> (Self, AudioCaptureProcessor) {
        let (sender, receiver) = audio_channel(64);
        let mode = Arc::new(AtomicListeningMode::new(ListeningMode::Continuous));
        let ptt_active = Arc::new(AtomicBool::new(false));
        let processor = AudioCaptureProcessor::new(
            sample_rate,
            channels,
            DEFAULT_CHUNK_SAMPLES,
            DEFAULT_WAVEFORM_BARS,
            mode.clone(),
            ptt_active.clone(),
            sender.clone(),
        )
        .expect("valid sample rate for mock capture");
        let handle = Self {
            stream: None,
            receiver: Some(receiver),
            sender,
            mode,
            ptt_active,
            rms_atomic: processor.rms_atomic(),
            rms_db_atomic: processor.rms_db_atomic(),
            mic_gain_bits: processor.gain_atomic(),
            echo_ducking_active: processor.echo_ducking_atomic(),
            clipping_samples: processor.clipping_samples_atomic(),
            stream_error: Arc::new(AtomicBool::new(false)),
            device_info: AudioDeviceInfo {
                id: "mock-input".to_string(),
                name: "Mock Input Device".to_string(),
                is_default: true,
                default_sample_rate: Some(sample_rate),
                default_channels: Some(channels),
            },
            device_sample_rate: sample_rate,
            device_channels: channels,
        };
        (handle, processor)
    }

    /// Returns metadata about the active input device.
    pub fn device_info(&self) -> &AudioDeviceInfo {
        &self.device_info
    }

    /// Returns the device hardware sample rate in Hz.
    pub fn device_sample_rate(&self) -> u32 {
        self.device_sample_rate
    }

    /// Returns the device hardware channel count.
    pub fn device_channels(&self) -> u16 {
        self.device_channels
    }

    /// Takes the receiver out of this handle (can only be called once).
    pub fn take_receiver(&mut self) -> Option<AudioInReceiver> {
        self.receiver.take()
    }

    /// Alias for `take_receiver` for ergonomic caller compatibility.
    pub fn receiver(&mut self) -> Option<AudioInReceiver> {
        self.take_receiver()
    }

    /// Returns a mutable reference to the receiver if not yet taken.
    pub fn receiver_mut(&mut self) -> Option<&mut AudioInReceiver> {
        self.receiver.as_mut()
    }

    /// Pauses the audio stream.
    pub fn pause(&self) -> Result<(), AudioInError> {
        if let Some(stream) = &self.stream {
            stream
                .pause()
                .map_err(|e| AudioInError::PauseStreamError(e.to_string()))?;
        }
        Ok(())
    }

    /// Resumes / starts playing the audio stream.
    pub fn resume(&self) -> Result<(), AudioInError> {
        if let Some(stream) = &self.stream {
            stream
                .play()
                .map_err(|e| AudioInError::PlayStreamError(e.to_string()))?;
        }
        Ok(())
    }
}

/// Starts microphone capture with the provided configuration.
///
/// # Errors
/// Returns typed `AudioInError` if no microphone is found or stream creation fails.
pub fn start_mic_capture(config: MicCaptureConfig) -> Result<MicCaptureHandle, AudioInError> {
    let device = find_input_device(config.device_name.as_deref())?;

    let dev_id_str = device.id().map(|id| format!("{id:?}")).unwrap_or_default();
    let dev_name = device
        .description()
        .map(|d| d.to_string())
        .unwrap_or_else(|_| "Unknown Device".to_string());

    let default_cfg = device
        .default_input_config()
        .map_err(|e| AudioInError::DefaultConfigError(e.to_string()))?;

    let sample_rate = default_cfg.sample_rate();
    let channels = default_cfg.channels();
    let sample_format = default_cfg.sample_format();

    let stream_config: cpal::StreamConfig = default_cfg.into();

    let (sender, receiver) = audio_channel(config.channel_capacity);
    let mode = Arc::new(AtomicListeningMode::new(config.initial_mode));
    let ptt_active = config
        .ptt_state
        .as_ref()
        .map(|p| p.as_arc())
        .unwrap_or_else(|| Arc::new(AtomicBool::new(config.initial_ptt_active)));

    let chunk_samples = if config.chunk_duration_ms > 0 {
        ((16000 * config.chunk_duration_ms) / 1000) as usize
    } else {
        DEFAULT_CHUNK_SAMPLES
    };

    let mut processor = AudioCaptureProcessor::new(
        sample_rate,
        channels,
        chunk_samples,
        config.num_waveform_bars,
        mode.clone(),
        ptt_active.clone(),
        sender.clone(),
    )?;

    let rms_atomic = processor.rms_atomic();
    let rms_db_atomic = processor.rms_db_atomic();
    let mic_gain_bits = processor.gain_atomic();
    let echo_ducking_active = processor.echo_ducking_atomic();
    let clipping_samples = processor.clipping_samples_atomic();

    info!(
        "Building CPAL input stream for '{}' (rate={}Hz, ch={}, format={:?}, chunk={} samples)",
        dev_name, sample_rate, channels, sample_format, chunk_samples
    );

    let stream_error = Arc::new(AtomicBool::new(false));
    let stream_error_cb = Arc::clone(&stream_error);
    let err_fn = move |err| {
        stream_error_cb.store(true, Ordering::Relaxed);
        warn!("CPAL input audio stream error: {err}");
    };

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            stream_config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                processor.process_interleaved(data);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => {
            let mut f32_scratch = Vec::with_capacity(4096);
            device.build_input_stream(
                stream_config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    f32_scratch.clear();
                    f32_scratch.reserve(data.len());
                    for &sample in data {
                        f32_scratch.push(orion_audio_dsp::pcm16_to_f32(sample));
                    }
                    processor.process_interleaved(&f32_scratch);
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let mut f32_scratch = Vec::with_capacity(4096);
            device.build_input_stream(
                stream_config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    f32_scratch.clear();
                    f32_scratch.reserve(data.len());
                    for &sample in data {
                        let norm = (sample as f32 - 32768.0) / 32768.0;
                        f32_scratch.push(norm);
                    }
                    processor.process_interleaved(&f32_scratch);
                },
                err_fn,
                None,
            )
        }
        _ => {
            return Err(AudioInError::BuildStreamError(format!(
                "unsupported device sample format: {sample_format:?}"
            )));
        }
    }
    .map_err(|e| AudioInError::BuildStreamError(e.to_string()))?;

    // In CPAL 0.18, streams are paused by default and must be explicitly played
    stream
        .play()
        .map_err(|e| AudioInError::PlayStreamError(e.to_string()))?;

    let device_info = AudioDeviceInfo {
        id: dev_id_str,
        name: dev_name,
        is_default: config.device_name.is_none(),
        default_sample_rate: Some(sample_rate),
        default_channels: Some(channels),
    };

    Ok(MicCaptureHandle {
        stream: Some(stream),
        receiver: Some(receiver),
        sender,
        mode,
        ptt_active,
        rms_atomic,
        rms_db_atomic,
        mic_gain_bits,
        echo_ducking_active,
        clipping_samples,
        stream_error,
        device_info,
        device_sample_rate: sample_rate,
        device_channels: channels,
    })
}
