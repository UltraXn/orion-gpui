//! Synthetic mock capture feed harness for deterministic testing.
//!
//! Allows simulating microphone hardware feeds with arbitrary sample rates,
//! channel counts, sine wave audio, or silence without requiring hardware devices.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::channel::{AudioChunk, AudioInReceiver, audio_channel};
use crate::error::AudioInError;
use crate::mode::{AtomicListeningMode, ListeningMode};
use crate::processor::{AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES, DEFAULT_WAVEFORM_BARS};

/// Synthetic audio capture feed for unit testing and CI environments.
pub struct MockAudioFeed {
    processor: AudioCaptureProcessor,
    receiver: AudioInReceiver,
    mode: Arc<AtomicListeningMode>,
    ptt_active: Arc<AtomicBool>,
    sample_rate: u32,
    channels: u16,
    phase: f32,
}

impl MockAudioFeed {
    /// Creates a new mock capture feed with specified device parameters.
    pub fn new(
        sample_rate: u32,
        channels: u16,
        chunk_samples: usize,
        num_waveform_bars: usize,
        initial_mode: ListeningMode,
        initial_ptt_active: bool,
    ) -> Result<Self, AudioInError> {
        let (sender, receiver) = audio_channel(128);
        let mode = Arc::new(AtomicListeningMode::new(initial_mode));
        let ptt_active = Arc::new(AtomicBool::new(initial_ptt_active));

        let processor = AudioCaptureProcessor::new(
            sample_rate,
            channels,
            if chunk_samples == 0 {
                DEFAULT_CHUNK_SAMPLES
            } else {
                chunk_samples
            },
            if num_waveform_bars == 0 {
                DEFAULT_WAVEFORM_BARS
            } else {
                num_waveform_bars
            },
            mode.clone(),
            ptt_active.clone(),
            sender,
        )?;

        Ok(Self {
            processor,
            receiver,
            mode,
            ptt_active,
            sample_rate,
            channels,
            phase: 0.0,
        })
    }

    /// Convenience constructor for standard 48kHz stereo mock input.
    pub fn new_48k_stereo(
        initial_mode: ListeningMode,
        initial_ptt_active: bool,
    ) -> Result<Self, AudioInError> {
        Self::new(
            48_000,
            2,
            DEFAULT_CHUNK_SAMPLES,
            DEFAULT_WAVEFORM_BARS,
            initial_mode,
            initial_ptt_active,
        )
    }

    /// Feeds raw interleaved samples directly into the capture processor.
    pub fn feed_samples(&mut self, samples: &[f32]) {
        self.processor.process_interleaved(samples);
    }

    /// Feeds a sine wave of the given frequency, duration in milliseconds, and amplitude.
    pub fn feed_sine(&mut self, duration_ms: u32, freq_hz: f32, amplitude: f32) {
        let num_frames = ((self.sample_rate as u64 * duration_ms as u64) / 1000) as usize;
        let mut interleaved = Vec::with_capacity(num_frames * self.channels as usize);
        let phase_inc = (2.0 * std::f32::consts::PI * freq_hz) / (self.sample_rate as f32);

        for _ in 0..num_frames {
            let s = (self.phase.sin() * amplitude).clamp(-1.0, 1.0);
            self.phase = (self.phase + phase_inc) % (2.0 * std::f32::consts::PI);

            for _ in 0..self.channels {
                interleaved.push(s);
            }
        }

        self.processor.process_interleaved(&interleaved);
    }

    /// Feeds pure silence for the given duration in milliseconds.
    pub fn feed_silence(&mut self, duration_ms: u32) {
        let num_frames = ((self.sample_rate as u64 * duration_ms as u64) / 1000) as usize;
        let total_samples = num_frames * self.channels as usize;
        let silence = vec![0.0f32; total_samples];
        self.processor.process_interleaved(&silence);
    }

    /// Sets the listening mode.
    pub fn set_listening_mode(&self, mode: ListeningMode) {
        self.mode.store(mode, std::sync::atomic::Ordering::Relaxed);
    }

    /// Returns the current listening mode.
    pub fn listening_mode(&self) -> ListeningMode {
        self.mode.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Sets the PTT active state.
    pub fn set_ptt_active(&self, active: bool) {
        self.ptt_active
            .store(active, std::sync::atomic::Ordering::Relaxed);
    }

    /// Returns whether PTT is currently active.
    pub fn is_ptt_active(&self) -> bool {
        self.ptt_active.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Pops all currently available chunks from the receiver queue.
    pub fn drain_chunks(&mut self) -> Vec<AudioChunk> {
        let mut chunks = Vec::new();
        while let Ok(chunk) = self.receiver.try_recv() {
            chunks.push(chunk);
        }
        chunks
    }

    /// Returns a mutable reference to the receiver.
    pub fn receiver_mut(&mut self) -> &mut AudioInReceiver {
        &mut self.receiver
    }

    /// Returns the most recent linear RMS volume level in `[0.0, 1.0]`.
    #[inline]
    pub fn current_rms(&self) -> f32 {
        self.processor.current_rms()
    }

    /// Returns the most recent RMS volume level in dBFS.
    #[inline]
    pub fn current_rms_db(&self) -> f32 {
        self.processor.current_rms_db()
    }

    /// Returns the total number of audio chunks dropped due to queue backpressure.
    #[inline]
    pub fn dropped_chunks(&self) -> u64 {
        self.receiver.dropped_chunks()
    }

    /// Resets the dropped chunks counter to zero, returning the previous count.
    #[inline]
    pub fn reset_dropped_chunks(&self) -> u64 {
        self.receiver.reset_dropped_chunks()
    }
}
