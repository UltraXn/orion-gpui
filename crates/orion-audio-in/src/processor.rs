//! Audio capture DSP processor.
//!
//! Handles multi-channel downmixing, sample rate resampling to exact 16000 Hz,
//! chunk framing (20–40ms), and live ListeningMode/PTT gating.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use orion_audio_dsp::{
    DEFAULT_DB_FLOOR, GEMINI_INPUT_SAMPLE_RATE, Resampler, compute_rms, compute_waveform_bars,
    downmix_to_mono_into, f32_to_pcm16_le_bytes, rms_to_db,
};

use crate::channel::{AudioChunk, AudioInSender};
use crate::error::AudioInError;
use crate::mode::{AtomicListeningMode, ListeningMode};

/// Default duration of a single audio chunk in milliseconds (20ms).
pub const DEFAULT_CHUNK_DURATION_MS: u32 = 20;

/// Default sample count for 20ms at 16000 Hz (320 samples = 640 bytes PCM16 LE).
pub const DEFAULT_CHUNK_SAMPLES: usize = 320;

/// Default number of waveform spectrum bars emitted for UI telemetry.
pub const DEFAULT_WAVEFORM_BARS: usize = 32;

/// Echo-suppression ducking multiplier (~ -12 dB) applied while OrionXn is speaking.
pub const ECHO_DUCKING_MULTIPLIER: f32 = 0.25;

/// Core processing engine that converts arbitrary raw audio stream inputs
/// to standard 16000 Hz PCM i16 LE mono chunks with waveform metering.
pub struct AudioCaptureProcessor {
    device_sample_rate: u32,
    device_channels: u16,
    chunk_samples: usize,
    num_waveform_bars: usize,
    resampler: Resampler,
    mode: Arc<AtomicListeningMode>,
    ptt_active: Arc<AtomicBool>,
    sender: AudioInSender,
    last_rms_bits: Arc<AtomicU32>,
    last_rms_db_bits: Arc<AtomicU32>,
    mic_gain_bits: Arc<AtomicU32>,
    echo_ducking_active: Arc<AtomicBool>,
    clipping_samples: Arc<AtomicU64>,
    mono_scratch: Vec<f32>,
    resampled_scratch: Vec<f32>,
    accumulated_samples: Vec<f32>,
}

impl AudioCaptureProcessor {
    /// Creates a new capture processor.
    ///
    /// # Arguments
    /// * `device_sample_rate` - Hardware sample rate of the input device in Hz.
    /// * `device_channels` - Hardware channel count of the input device (e.g. 1 mono, 2 stereo).
    /// * `chunk_samples` - Desired chunk size in samples at 16000 Hz (e.g. 320 for 20ms, 480 for 30ms).
    /// * `num_waveform_bars` - Number of visualization bars to compute (e.g. 32 or 64).
    /// * `mode` - Shared atomic listening mode (`Continuous`, `PushToTalk`, `Muted`).
    /// * `ptt_active` - Shared atomic PTT flag.
    /// * `sender` - Bounded channel sender for output chunks.
    pub fn new(
        device_sample_rate: u32,
        device_channels: u16,
        chunk_samples: usize,
        num_waveform_bars: usize,
        mode: Arc<AtomicListeningMode>,
        ptt_active: Arc<AtomicBool>,
        sender: AudioInSender,
    ) -> Result<Self, AudioInError> {
        let chunk_size = if chunk_samples == 0 {
            DEFAULT_CHUNK_SAMPLES
        } else {
            chunk_samples
        };

        let bars = if num_waveform_bars == 0 {
            DEFAULT_WAVEFORM_BARS
        } else {
            num_waveform_bars
        };

        let resampler = Resampler::cubic(device_sample_rate, GEMINI_INPUT_SAMPLE_RATE)?;

        Ok(Self {
            device_sample_rate,
            device_channels: device_channels.max(1),
            chunk_samples: chunk_size,
            num_waveform_bars: bars,
            resampler,
            mode,
            ptt_active,
            sender,
            last_rms_bits: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            last_rms_db_bits: Arc::new(AtomicU32::new(DEFAULT_DB_FLOOR.to_bits())),
            mic_gain_bits: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            echo_ducking_active: Arc::new(AtomicBool::new(false)),
            clipping_samples: Arc::new(AtomicU64::new(0)),
            mono_scratch: Vec::with_capacity(4096),
            resampled_scratch: Vec::with_capacity(4096),
            accumulated_samples: Vec::with_capacity(chunk_size * 4),
        })
    }

    /// Processes an interleaved slice of input `f32` audio samples.
    ///
    /// Downmixes multi-channel input to mono, applies gain and echo ducking with
    /// clipping detection/clamping, resamples to 16000 Hz, chunks into
    /// `chunk_samples` frames, applies PTT/Mute gating, computes waveform bars,
    /// and pushes chunks into the non-blocking channel.
    pub fn process_interleaved(&mut self, input: &[f32]) {
        if input.is_empty() {
            return;
        }

        // 1. Downmix to mono
        self.mono_scratch.clear();
        downmix_to_mono_into(input, self.device_channels as usize, &mut self.mono_scratch);

        // 1b. Apply mic gain & echo ducking, detect clipping (|s| >= 0.99), and clamp before resampling/RMS
        let raw_gain = f32::from_bits(self.mic_gain_bits.load(Ordering::Relaxed));
        let gain = if raw_gain.is_finite() {
            raw_gain.clamp(0.0, 2.0)
        } else {
            1.0
        };
        let duck = if self.echo_ducking_active.load(Ordering::Relaxed) {
            ECHO_DUCKING_MULTIPLIER
        } else {
            1.0
        };
        let scale = gain * duck;
        let mut clipped = 0u64;
        for sample in &mut self.mono_scratch {
            let scaled = *sample * scale;
            if scaled.abs() >= 0.99 {
                clipped += 1;
            }
            *sample = scaled.clamp(-1.0, 1.0);
        }
        if clipped > 0 {
            self.clipping_samples.fetch_add(clipped, Ordering::Relaxed);
        }

        // 2. Resample to 16000 Hz
        self.resampled_scratch.clear();
        self.resampler
            .process_into(&self.mono_scratch, &mut self.resampled_scratch);

        // 3. Accumulate into 16kHz buffer
        self.accumulated_samples
            .extend_from_slice(&self.resampled_scratch);

        // 4. Emit complete chunks
        while self.accumulated_samples.len() >= self.chunk_samples {
            let chunk = &self.accumulated_samples[..self.chunk_samples];
            let out_chunk = self.create_chunk(chunk);
            self.sender.send(out_chunk);
            self.accumulated_samples.drain(..self.chunk_samples);
        }
    }

    /// Internal helper to evaluate gating, waveform bars, RMS metering, and PCM packing.
    fn create_chunk(&self, chunk: &[f32]) -> AudioChunk {
        let mode = self.mode.load(Ordering::Relaxed);
        let ptt = self.ptt_active.load(Ordering::Relaxed);

        // Waveform bars and RMS metering calculation:
        // When Muted: 0.0 flatline bars, 0.0 RMS and floor dB.
        // Otherwise: always preserved from local mic samples so user sees level before speaking!
        let (waveform_bars, rms, rms_db) = if mode == ListeningMode::Muted {
            (
                vec![0.0f32; self.num_waveform_bars],
                0.0f32,
                DEFAULT_DB_FLOOR,
            )
        } else {
            let bars = compute_waveform_bars(chunk, self.num_waveform_bars);
            let r = compute_rms(chunk);
            let db = rms_to_db(r, DEFAULT_DB_FLOOR);
            (bars, r, db)
        };

        self.last_rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.last_rms_db_bits
            .store(rms_db.to_bits(), Ordering::Relaxed);

        // Outgoing PCM frame gating:
        // - Continuous: always emit
        // - PushToTalk: emit only when ptt_active == true
        // - Muted: suppress outgoing frames
        let is_uplink_active = match mode {
            ListeningMode::Continuous => true,
            ListeningMode::PushToTalk => ptt,
            ListeningMode::Muted => false,
        };

        let pcm = if is_uplink_active {
            f32_to_pcm16_le_bytes(chunk)
        } else {
            Vec::new() // Suppress outgoing WS frames!
        };

        (pcm, waveform_bars)
    }

    /// Resets resampler history and clears accumulated buffers and RMS meters.
    pub fn reset(&mut self) {
        self.resampler.reset();
        self.last_rms_bits
            .store(0.0f32.to_bits(), Ordering::Relaxed);
        self.last_rms_db_bits
            .store(DEFAULT_DB_FLOOR.to_bits(), Ordering::Relaxed);
        self.mono_scratch.clear();
        self.resampled_scratch.clear();
        self.accumulated_samples.clear();
    }

    /// Returns the most recent linear RMS volume level in `[0.0, 1.0]`.
    #[inline]
    pub fn current_rms(&self) -> f32 {
        f32::from_bits(self.last_rms_bits.load(Ordering::Relaxed))
    }

    /// Returns the most recent RMS level in decibels full scale (dBFS), clamped at `DEFAULT_DB_FLOOR`.
    #[inline]
    pub fn current_rms_db(&self) -> f32 {
        f32::from_bits(self.last_rms_db_bits.load(Ordering::Relaxed))
    }

    /// Returns a shared reference to the atomic RMS bits (`f32::to_bits()`).
    pub fn rms_atomic(&self) -> Arc<AtomicU32> {
        self.last_rms_bits.clone()
    }

    /// Returns a shared reference to the atomic RMS dB bits (`f32::to_bits()`).
    pub fn rms_db_atomic(&self) -> Arc<AtomicU32> {
        self.last_rms_db_bits.clone()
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
    #[inline]
    pub fn gain(&self) -> f32 {
        f32::from_bits(self.mic_gain_bits.load(Ordering::Relaxed))
    }

    /// Enables or disables echo ducking (`ECHO_DUCKING_MULTIPLIER`).
    pub fn set_echo_ducking_active(&self, active: bool) {
        self.echo_ducking_active.store(active, Ordering::Relaxed);
    }

    /// Returns whether echo ducking is currently active.
    #[inline]
    pub fn is_echo_ducking_active(&self) -> bool {
        self.echo_ducking_active.load(Ordering::Relaxed)
    }

    /// Returns the cumulative count of mono samples whose post-gain magnitude reached `>= 0.99`.
    #[inline]
    pub fn clipping_samples(&self) -> u64 {
        self.clipping_samples.load(Ordering::Relaxed)
    }

    /// Returns a shared reference to the atomic mic gain bits (`f32::to_bits()`).
    pub fn gain_atomic(&self) -> Arc<AtomicU32> {
        self.mic_gain_bits.clone()
    }

    /// Returns a shared reference to the atomic echo-ducking flag.
    pub fn echo_ducking_atomic(&self) -> Arc<AtomicBool> {
        self.echo_ducking_active.clone()
    }

    /// Returns a shared reference to the atomic clipping sample counter.
    pub fn clipping_samples_atomic(&self) -> Arc<AtomicU64> {
        self.clipping_samples.clone()
    }

    /// Returns the configured input sample rate.
    pub fn device_sample_rate(&self) -> u32 {
        self.device_sample_rate
    }

    /// Returns the configured input channels.
    pub fn device_channels(&self) -> u16 {
        self.device_channels
    }

    /// Returns the chunk size in 16000 Hz samples.
    pub fn chunk_samples(&self) -> usize {
        self.chunk_samples
    }

    /// Returns the number of waveform bars configured.
    pub fn num_waveform_bars(&self) -> usize {
        self.num_waveform_bars
    }
}
