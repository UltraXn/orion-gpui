//! Core audio output engine managing PC speaker playback, CPAL stream lifecycle,
//! lock-free ring buffering, and real-time visualization.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig, SupportedStreamConfig};
use parking_lot::Mutex;

use crate::converter::PlaybackConverter;
use crate::device::{AudioOutputDeviceInfo, find_output_device};
use crate::error::AudioOutError;
use crate::ring_buffer::{AudioRingBuffer, DEFAULT_RING_BUFFER_CAPACITY};

/// Minimum playback ring capacity, in seconds of audio at the device sample rate.
///
/// `voice_gateway.py` buffers up to 10 s per client and Gemini Live sends speech in
/// bursts faster than real time; 12 s leaves headroom so a burst is never truncated.
pub const MIN_RING_BUFFER_SECONDS: usize = 12;

/// Ring capacity actually used for a device: the configured one, but never less than
/// [`MIN_RING_BUFFER_SECONDS`] at `sample_rate`.
fn effective_ring_capacity(configured: usize, sample_rate: u32) -> usize {
    configured.max(sample_rate as usize * MIN_RING_BUFFER_SECONDS)
}

/// Configuration options for the audio output engine.
#[derive(Debug, Clone)]
pub struct AudioOutputConfig {
    /// Desired output device name (or None for system default).
    pub device_name: Option<String>,
    /// Capacity of playback ring buffer in mono samples. The engine raises it to at
    /// least [`MIN_RING_BUFFER_SECONDS`] of audio at the device sample rate.
    pub ring_buffer_capacity: usize,
    /// Initial playback volume (`0.0..=1.0`).
    pub initial_volume: f32,
}

impl Default for AudioOutputConfig {
    fn default() -> Self {
        Self {
            device_name: None,
            ring_buffer_capacity: DEFAULT_RING_BUFFER_CAPACITY,
            initial_volume: 1.0,
        }
    }
}

/// Helper to get current Unix timestamp in milliseconds.
#[inline]
pub(crate) fn current_time_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Shared lock-free handles cloned under a brief read lock so slow CPAL device
/// opening in [`AudioOutputEngine::prepare_rebind`] runs with no engine lock held (`S24a`).
#[derive(Clone)]
pub struct RebindHandles {
    is_mock: bool,
    current_sample_rate: u32,
    current_channels: u16,
    ring_buffer: Arc<AudioRingBuffer>,
    last_active_time: Arc<AtomicU64>,
    last_rms: Arc<AtomicU32>,
    visual_buffer: Arc<Mutex<Vec<f32>>>,
    volume: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
}

/// Prepared but unstarted output stream produced by [`AudioOutputEngine::prepare_rebind`] (`S24a`).
pub enum PreparedRebind {
    Mock {
        info: AudioOutputDeviceInfo,
    },
    Real {
        stream: cpal::Stream,
        stream_error: Arc<AtomicBool>,
        info: AudioOutputDeviceInfo,
        sample_rate: u32,
        channels: u16,
        new_converter: Option<Box<PlaybackConverter>>,
    },
}

/// Real-time audio playback engine for PC speakers.
///
/// Handles:
/// - Ingestion of 24000 Hz signed 16-bit PCM mono bytes from Gemini Live / `voice_gateway.py`.
/// - Automatic resampling from 24000 Hz to target device rate (48000, 44100, etc.).
/// - Channel duplication (mono -> stereo / multi-channel).
/// - Instantaneous barge-in `flush()` (<10ms cutoff without stream tear-down).
/// - Current output waveform bars and `is_playing()` activity state.
pub struct AudioOutputEngine {
    device_name: String,
    sample_rate: u32,
    channels: u16,
    ring_buffer: Arc<AudioRingBuffer>,
    converter: Mutex<PlaybackConverter>,
    volume: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    last_active_time: Arc<AtomicU64>,
    last_rms: Arc<AtomicU32>,
    visual_buffer: Arc<Mutex<Vec<f32>>>,
    stream_error: Arc<AtomicBool>,
    is_mock: bool,
    _stream: Option<cpal::Stream>,
}

impl AudioOutputEngine {
    #[allow(clippy::too_many_arguments)]
    fn build_output_stream_paused(
        device: &cpal::Device,
        supported_config: SupportedStreamConfig,
        ring_buffer: &Arc<AudioRingBuffer>,
        last_active_time: &Arc<AtomicU64>,
        last_rms: &Arc<AtomicU32>,
        visual_buffer: &Arc<Mutex<Vec<f32>>>,
        volume: &Arc<AtomicU32>,
        muted: &Arc<AtomicBool>,
        stream_error: &Arc<AtomicBool>,
    ) -> Result<cpal::Stream, AudioOutError> {
        let channels = supported_config.channels();
        let sample_format = supported_config.sample_format();
        let stream_config: StreamConfig = supported_config.into();
        let rb_clone = Arc::clone(ring_buffer);
        let lat_clone = Arc::clone(last_active_time);
        let lrms_clone = Arc::clone(last_rms);
        let vis_clone = Arc::clone(visual_buffer);
        let vol_clone = Arc::clone(volume);
        let mute_clone = Arc::clone(muted);
        let ch_count = channels as usize;

        let err_flag = Arc::clone(stream_error);
        let err_fn = move |err| {
            err_flag.store(true, Ordering::Release);
            eprintln!("[orion-audio-out] Audio stream runtime error: {err}");
        };

        let stream = match sample_format {
            SampleFormat::F32 => device
                .build_output_stream(
                    stream_config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        Self::callback_f32(
                            data,
                            ch_count,
                            &rb_clone,
                            &lat_clone,
                            &lrms_clone,
                            &vis_clone,
                            &vol_clone,
                            &mute_clone,
                        );
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AudioOutError::StreamBuildError(e.to_string()))?,
            SampleFormat::I16 => device
                .build_output_stream(
                    stream_config,
                    move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                        Self::callback_i16(
                            data,
                            ch_count,
                            &rb_clone,
                            &lat_clone,
                            &lrms_clone,
                            &vis_clone,
                            &vol_clone,
                            &mute_clone,
                        );
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AudioOutError::StreamBuildError(e.to_string()))?,
            unsupported => {
                return Err(AudioOutError::StreamBuildError(format!(
                    "unsupported output sample format: {unsupported}"
                )));
            }
        };

        Ok(stream)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_output_stream(
        device: &cpal::Device,
        supported_config: SupportedStreamConfig,
        ring_buffer: &Arc<AudioRingBuffer>,
        last_active_time: &Arc<AtomicU64>,
        last_rms: &Arc<AtomicU32>,
        visual_buffer: &Arc<Mutex<Vec<f32>>>,
        volume: &Arc<AtomicU32>,
        muted: &Arc<AtomicBool>,
        stream_error: &Arc<AtomicBool>,
    ) -> Result<cpal::Stream, AudioOutError> {
        let stream = Self::build_output_stream_paused(
            device,
            supported_config,
            ring_buffer,
            last_active_time,
            last_rms,
            visual_buffer,
            volume,
            muted,
            stream_error,
        )?;
        stream
            .play()
            .map_err(|e| AudioOutError::StreamPlayError(e.to_string()))?;

        Ok(stream)
    }

    /// Creates and starts an `AudioOutputEngine` using the default or configured CPAL output device.
    ///
    /// # Errors
    /// Returns `AudioOutError::NoOutputDevice` if no audio output hardware is present,
    /// or `AudioOutError::StreamBuildError` if the device cannot be opened.
    pub fn try_new(config: AudioOutputConfig) -> Result<Self, AudioOutError> {
        let (device, info) = find_output_device(config.device_name.as_deref())?;
        let device_name = info.name;

        let supported_config = device
            .default_output_config()
            .map_err(|e| AudioOutError::ConfigQueryFailed(e.to_string()))?;

        let sample_rate = supported_config.sample_rate();
        let channels = supported_config.channels();

        let ring_buffer = Arc::new(AudioRingBuffer::new(effective_ring_capacity(
            config.ring_buffer_capacity,
            sample_rate,
        )));
        let converter = Mutex::new(PlaybackConverter::new(sample_rate)?);
        let volume = Arc::new(AtomicU32::new(
            config.initial_volume.clamp(0.0, 1.0).to_bits(),
        ));
        let muted = Arc::new(AtomicBool::new(false));
        let last_active_time = Arc::new(AtomicU64::new(0));
        let last_rms = Arc::new(AtomicU32::new(0));
        let visual_buffer = Arc::new(Mutex::new(Vec::with_capacity(2048)));
        let stream_error = Arc::new(AtomicBool::new(false));

        let stream = Self::build_output_stream(
            &device,
            supported_config,
            &ring_buffer,
            &last_active_time,
            &last_rms,
            &visual_buffer,
            &volume,
            &muted,
            &stream_error,
        )?;

        Ok(Self {
            device_name,
            sample_rate,
            channels,
            ring_buffer,
            converter,
            volume,
            muted,
            last_active_time,
            last_rms,
            visual_buffer,
            stream_error,
            is_mock: false,
            _stream: Some(stream),
        })
    }

    fn new_headless(sample_rate: u32, channels: u16, device_name: &str, is_mock: bool) -> Self {
        let ring_buffer = Arc::new(AudioRingBuffer::new(effective_ring_capacity(
            DEFAULT_RING_BUFFER_CAPACITY,
            sample_rate,
        )));
        let converter = Mutex::new(
            PlaybackConverter::new(sample_rate).expect("valid sample rate for headless converter"),
        );

        Self {
            device_name: device_name.to_string(),
            sample_rate,
            channels,
            ring_buffer,
            converter,
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            muted: Arc::new(AtomicBool::new(false)),
            last_active_time: Arc::new(AtomicU64::new(0)),
            last_rms: Arc::new(AtomicU32::new(0)),
            visual_buffer: Arc::new(Mutex::new(Vec::with_capacity(2048))),
            stream_error: Arc::new(AtomicBool::new(false)),
            is_mock,
            _stream: None,
        }
    }

    /// Creates an in-memory mock engine without opening real hardware streams.
    ///
    /// Ideal for unit tests, headless test environments, or verification without sound cards.
    pub fn new_mock(sample_rate: u32, channels: u16) -> Self {
        Self::new_headless(sample_rate, channels, "Mock Audio Device", true)
    }

    /// Creates an unattached live engine when startup has no output hardware (`S24a`).
    ///
    /// Unlike [`Self::new_mock`], `is_mock()` is `false`, so selecting an output device later
    /// via `rebind_device` / `prepare_rebind` opens a real CPAL stream instead of faking `Ok`.
    pub fn new_unattached(sample_rate: u32, channels: u16) -> Self {
        Self::new_headless(sample_rate, channels, "Unavailable", false)
    }

    /// Simulates execution of the real-time audio callback for test harnesses and mock engines.
    pub fn process_mock_callback_f32(&self, output: &mut [f32]) {
        Self::callback_f32(
            output,
            self.channels as usize,
            &self.ring_buffer,
            &self.last_active_time,
            &self.last_rms,
            &self.visual_buffer,
            &self.volume,
            &self.muted,
        );
    }

    /// Simulates execution of the real-time audio callback for i16 streams.
    pub fn process_mock_callback_i16(&self, output: &mut [i16]) {
        Self::callback_i16(
            output,
            self.channels as usize,
            &self.ring_buffer,
            &self.last_active_time,
            &self.last_rms,
            &self.visual_buffer,
            &self.volume,
            &self.muted,
        );
    }

    /// Ingests incoming 24000 Hz PCM signed 16-bit LE mono audio bytes from `voice_gateway.py`.
    ///
    /// Converts bytes to `f32`, streamingly resamples to device sample rate, and enqueues
    /// samples into the lock-free playback ring buffer.
    ///
    /// Returns the number of target-rate samples queued.
    ///
    /// # Errors
    /// Returns [`AudioOutError::BufferOverflow`] if the ring buffer could not hold the
    /// whole chunk: `written` samples were queued and `dropped` were discarded. The ring
    /// holds at least [`MIN_RING_BUFFER_SECONDS`] of audio, so this only happens if the
    /// producer runs that far ahead of playback (or nothing is consuming).
    pub fn push_pcm24k(&self, pcm_bytes: &[u8]) -> Result<usize, AudioOutError> {
        if pcm_bytes.is_empty() {
            return Ok(0);
        }

        let mut conv = self.converter.lock();
        let samples = conv.convert_pcm24k_to_f32(pcm_bytes);
        if samples.is_empty() {
            return Ok(0);
        }

        let written = self.ring_buffer.push_samples(&samples);
        if written < samples.len() {
            return Err(AudioOutError::BufferOverflow {
                written,
                dropped: samples.len() - written,
            });
        }
        Ok(written)
    }

    /// Instantaneous Gemini Live barge-in / `{"type": "interrupted"}` method.
    ///
    /// Discards all queued playback, increments the ring generation counter,
    /// clears resampler phase, and silences all visual telemetry, without tearing
    /// down the audio device.
    ///
    /// Serialized with [`Self::push_pcm24k`] through the converter lock: a push that is
    /// in flight when `flush()` is called is discarded too, never left queued after it.
    ///
    /// The call itself takes microseconds. The audible cut-off adds at most one device
    /// buffer period (the callback that is already running, `BufferSize::Default`).
    pub fn flush(&self) {
        // 1. Take the producer lock first so an in-flight push cannot land after the flush.
        let mut conv = self.converter.lock();

        // 2. Discard everything queued and advance generation
        self.ring_buffer.flush();

        // 3. Clear resampler phase and scratch history
        conv.reset();
        drop(conv);

        // 3. Clear speaking and visual state
        self.last_active_time.store(0, Ordering::Release);
        self.last_rms.store(0, Ordering::Release);
        if let Some(mut vis) = self.visual_buffer.try_lock() {
            vis.clear();
        }
    }

    /// Returns `true` if audio is actively playing or queued in the ring buffer.
    pub fn is_playing(&self) -> bool {
        if self.ring_buffer.available_samples() > 0 {
            return true;
        }

        let last = self.last_active_time.load(Ordering::Acquire);
        if last == 0 {
            return false;
        }

        let now = current_time_millis();
        now.saturating_sub(last) < 150
    }

    /// Extracts real-time normalized waveform visualization bars (`[0.0, 1.0]`)
    /// for UI spectrum / audio visualizer components in GPUI.
    ///
    /// Returns all zeroes when silent, flushed, or not playing.
    pub fn waveform_bars(&self, num_bars: usize) -> Vec<f32> {
        if !self.is_playing() {
            return vec![0.0; num_bars];
        }

        let guard = self.visual_buffer.lock();
        if guard.is_empty() {
            return vec![0.0; num_bars];
        }

        orion_audio_dsp::compute_waveform_bars(&guard, num_bars)
    }

    /// Current root-mean-square (RMS) amplitude in `[0.0, 1.0]`.
    pub fn current_rms(&self) -> f32 {
        if !self.is_playing() {
            0.0
        } else {
            f32::from_bits(self.last_rms.load(Ordering::Acquire))
        }
    }

    /// Active output device name.
    #[inline]
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Active output device sample rate in Hz (e.g. 48000, 44100).
    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Active output channel count (1 = mono, 2 = stereo).
    #[inline]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Reference to internal playback ring buffer.
    #[inline]
    pub fn ring_buffer(&self) -> &Arc<AudioRingBuffer> {
        &self.ring_buffer
    }

    /// Sets playback volume (`0.0..=1.0`).
    pub fn set_volume(&self, vol: f32) {
        let clean = vol.clamp(0.0, 1.0);
        self.volume.store(clean.to_bits(), Ordering::Release);
    }

    /// Current playback volume.
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Acquire))
    }

    /// Sets mute state.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }

    /// Returns `true` if muted.
    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    /// Returns `true` if this engine is an in-memory mock (`new_mock`).
    pub fn is_mock(&self) -> bool {
        self.is_mock
    }

    /// Returns `true` if a live CPAL output stream handle is currently attached.
    pub fn has_active_stream(&self) -> bool {
        self._stream.is_some()
    }

    /// Returns `true` if CPAL reported a runtime output stream error (e.g. device unplugged).
    pub fn has_stream_error(&self) -> bool {
        self.stream_error.load(Ordering::Acquire)
    }

    /// Drops an errored CPAL stream and isolates `self.stream_error` with a fresh `Arc`
    /// so late teardown callbacks from the old stream cannot re-trigger the watchdog (`S24a`).
    pub fn detach_errored_stream(&mut self) {
        self._stream = None;
        self.stream_error = Arc::new(AtomicBool::new(false));
    }

    /// Captures shared `Arc` handles under a brief read lock for lock-free [`Self::prepare_rebind`].
    pub fn rebind_handles(&self) -> RebindHandles {
        RebindHandles {
            is_mock: self.is_mock,
            current_sample_rate: self.sample_rate,
            current_channels: self.channels,
            ring_buffer: Arc::clone(&self.ring_buffer),
            last_active_time: Arc::clone(&self.last_active_time),
            last_rms: Arc::clone(&self.last_rms),
            visual_buffer: Arc::clone(&self.visual_buffer),
            volume: Arc::clone(&self.volume),
            muted: Arc::clone(&self.muted),
        }
    }

    /// Phase 1 of output hot-swap (`S24a`): opens and builds a paused CPAL stream with NO
    /// engine lock held, using an isolated `stream_error` `Arc`.
    pub fn prepare_rebind(
        handles: &RebindHandles,
        device_name: Option<String>,
    ) -> Result<PreparedRebind, AudioOutError> {
        let requested = device_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if handles.is_mock {
            let is_default = requested.is_none();
            let name = requested.unwrap_or_else(|| "Mock Audio Device".to_string());
            return Ok(PreparedRebind::Mock {
                info: AudioOutputDeviceInfo {
                    id: name.clone(),
                    name,
                    is_default,
                    default_sample_rate: Some(handles.current_sample_rate),
                    default_channels: Some(handles.current_channels),
                },
            });
        }

        let (device, info) = find_output_device(requested.as_deref())?;
        let supported_config = device
            .default_output_config()
            .map_err(|e| AudioOutError::ConfigQueryFailed(e.to_string()))?;
        let new_sample_rate = supported_config.sample_rate();
        let new_channels = supported_config.channels();
        let new_converter = if new_sample_rate != handles.current_sample_rate {
            Some(Box::new(PlaybackConverter::new(new_sample_rate)?))
        } else {
            None
        };

        let new_stream_error = Arc::new(AtomicBool::new(false));
        let stream = Self::build_output_stream_paused(
            &device,
            supported_config,
            &handles.ring_buffer,
            &handles.last_active_time,
            &handles.last_rms,
            &handles.visual_buffer,
            &handles.volume,
            &handles.muted,
            &new_stream_error,
        )?;

        Ok(PreparedRebind::Real {
            stream,
            stream_error: new_stream_error,
            info,
            sample_rate: new_sample_rate,
            channels: new_channels,
            new_converter,
        })
    }

    /// Phase 2 of output hot-swap (`S24a`): drops the previous stream FIRST so the SPSC
    /// single-consumer invariant holds, swaps converter if needed, then starts the new stream.
    pub fn commit_rebind(
        &mut self,
        prepared: PreparedRebind,
    ) -> Result<AudioOutputDeviceInfo, AudioOutError> {
        match prepared {
            PreparedRebind::Mock { info } => {
                self.device_name = info.name.clone();
                self.stream_error = Arc::new(AtomicBool::new(false));
                Ok(info)
            }
            PreparedRebind::Real {
                stream,
                stream_error,
                info,
                sample_rate,
                channels,
                new_converter,
            } => {
                // Drop old consumer BEFORE calling play() on the new stream (SPSC invariant).
                self._stream = None;
                self.stream_error = Arc::new(AtomicBool::new(false));
                if let Some(conv) = new_converter {
                    *self.converter.lock() = *conv;
                }
                stream
                    .play()
                    .map_err(|e| AudioOutError::StreamPlayError(e.to_string()))?;
                self.sample_rate = sample_rate;
                self.channels = channels;
                self.device_name = info.name.clone();
                self.stream_error = stream_error;
                self._stream = Some(stream);
                Ok(info)
            }
        }
    }

    /// Hot-swaps the active output device while preserving `Arc<AudioRingBuffer>`, `volume`,
    /// and `muted`. In mock mode (`new_mock`), updates `device_name` in memory and returns `Ok`.
    pub fn rebind_device(
        &mut self,
        device_name: Option<String>,
    ) -> Result<AudioOutputDeviceInfo, AudioOutError> {
        let handles = self.rebind_handles();
        let prepared = Self::prepare_rebind(&handles, device_name)?;
        self.commit_rebind(prepared)
    }

    /// Plays a 250 ms (6000 samples @ 24 kHz) Hann-windowed 440 Hz sine test tone at amplitude `0.35`.
    pub fn play_test_tone(&self) -> Result<usize, AudioOutError> {
        const TEST_TONE_SAMPLES: usize = 6000;
        const TEST_TONE_FREQ_HZ: f32 = 440.0;
        const TEST_TONE_AMPLITUDE: f32 = 0.35;
        const OUTPUT_RATE: f32 = orion_audio_dsp::GEMINI_OUTPUT_SAMPLE_RATE as f32;

        let mut pcm_bytes = Vec::with_capacity(TEST_TONE_SAMPLES * 2);
        let denom = (TEST_TONE_SAMPLES - 1) as f32;
        for i in 0..TEST_TONE_SAMPLES {
            let idx = i as f32;
            let hann = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * idx / denom).cos());
            let sample = (2.0 * std::f32::consts::PI * TEST_TONE_FREQ_HZ * idx / OUTPUT_RATE).sin()
                * TEST_TONE_AMPLITUDE
                * hann;
            let pcm_i16 = orion_audio_dsp::f32_to_pcm16(sample);
            pcm_bytes.extend_from_slice(&pcm_i16.to_le_bytes());
        }

        self.push_pcm24k(&pcm_bytes)
    }

    /// Real-time audio callback for `f32` streams.
    ///
    /// Strictly lock-free and allocation-free in steady state.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn callback_f32(
        output: &mut [f32],
        channels: usize,
        ring_buffer: &AudioRingBuffer,
        last_active: &AtomicU64,
        last_rms: &AtomicU32,
        visual: &Mutex<Vec<f32>>,
        volume: &AtomicU32,
        muted: &AtomicBool,
    ) {
        let frame_count = output.len() / channels;
        if frame_count == 0 {
            return;
        }

        let gain = if muted.load(Ordering::Relaxed) {
            0.0f32
        } else {
            f32::from_bits(volume.load(Ordering::Relaxed)).clamp(0.0, 1.0)
        };

        // Process in bounded chunks of up to 1024 frames to avoid dynamic heap allocations
        const CHUNK_SIZE: usize = 1024;
        let mut mono_scratch = [0.0f32; CHUNK_SIZE];

        let mut processed_frames = 0;
        let mut _total_popped = 0;
        let mut active_frames = 0;
        let mut sum_sq = 0.0f32;

        while processed_frames < frame_count {
            let chunk_frames = (frame_count - processed_frames).min(CHUNK_SIZE);
            let popped = ring_buffer.pop_samples(&mut mono_scratch[..chunk_frames]);
            _total_popped += popped;

            for (f, &s) in mono_scratch[..chunk_frames].iter().enumerate() {
                let scaled = s * gain;
                if scaled.abs() > 0.0001 {
                    active_frames += 1;
                    sum_sq += scaled * scaled;
                }
                let base = (processed_frames + f) * channels;
                for c in 0..channels {
                    output[base + c] = scaled;
                }
            }

            processed_frames += chunk_frames;
        }

        if active_frames > 0 {
            last_active.store(current_time_millis(), Ordering::Release);
            let rms = (sum_sq / (active_frames as f32)).sqrt().clamp(0.0, 1.0);
            last_rms.store(rms.to_bits(), Ordering::Release);

            // Non-blocking try_lock so audio thread is never blocked by UI
            if let Some(mut vis) = visual.try_lock() {
                let needed = active_frames.min(512);
                vis.clear();
                for &s in mono_scratch[..needed].iter() {
                    vis.push(s * gain);
                }
            }
        }
    }

    /// Real-time audio callback for `i16` streams.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn callback_i16(
        output: &mut [i16],
        channels: usize,
        ring_buffer: &AudioRingBuffer,
        last_active: &AtomicU64,
        last_rms: &AtomicU32,
        visual: &Mutex<Vec<f32>>,
        volume: &AtomicU32,
        muted: &AtomicBool,
    ) {
        let frame_count = output.len() / channels;
        if frame_count == 0 {
            return;
        }

        let gain = if muted.load(Ordering::Relaxed) {
            0.0f32
        } else {
            f32::from_bits(volume.load(Ordering::Relaxed)).clamp(0.0, 1.0)
        };

        const CHUNK_SIZE: usize = 1024;
        let mut mono_scratch = [0.0f32; CHUNK_SIZE];

        let mut processed_frames = 0;
        let mut active_frames = 0;
        let mut sum_sq = 0.0f32;

        while processed_frames < frame_count {
            let chunk_frames = (frame_count - processed_frames).min(CHUNK_SIZE);
            ring_buffer.pop_samples(&mut mono_scratch[..chunk_frames]);

            for (f, &s) in mono_scratch[..chunk_frames].iter().enumerate() {
                let scaled = s * gain;
                if scaled.abs() > 0.0001 {
                    active_frames += 1;
                    sum_sq += scaled * scaled;
                }
                let pcm = orion_audio_dsp::f32_to_pcm16(scaled);
                let base = (processed_frames + f) * channels;
                for c in 0..channels {
                    output[base + c] = pcm;
                }
            }

            processed_frames += chunk_frames;
        }

        if active_frames > 0 {
            last_active.store(current_time_millis(), Ordering::Release);
            let rms = (sum_sq / (active_frames as f32)).sqrt().clamp(0.0, 1.0);
            last_rms.store(rms.to_bits(), Ordering::Release);

            if let Some(mut vis) = visual.try_lock() {
                let needed = active_frames.min(512);
                vis.clear();
                for &s in mono_scratch[..needed].iter() {
                    vis.push(s * gain);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mock_engine_push_and_play() {
        let engine = AudioOutputEngine::new_mock(48000, 2);
        assert_eq!(engine.sample_rate(), 48000);
        assert_eq!(engine.channels(), 2);
        assert!(!engine.is_playing());

        // Create 240 samples @ 24k = 10ms of 1000 Hz tone
        let mut pcm = Vec::with_capacity(480);
        for i in 0..240 {
            let t = (i as f32) / 24000.0;
            let val = ((2.0 * std::f32::consts::PI * 1000.0 * t).sin() * 25000.0) as i16;
            pcm.extend_from_slice(&val.to_le_bytes());
        }

        let pushed = engine.push_pcm24k(&pcm).expect("push failed");
        assert!(pushed > 0);
        assert!(engine.is_playing());

        // Simulate audio callback consuming frames via helper
        let mut device_output = [0.0f32; 960]; // 480 stereo frames
        engine.process_mock_callback_f32(&mut device_output);

        // Verify stereo duplication (L == R)
        for f in 0..480 {
            assert_eq!(device_output[f * 2], device_output[f * 2 + 1]);
        }
    }

    #[test]
    fn test_mock_engine_instant_barge_in_flush() {
        let engine = AudioOutputEngine::new_mock(48000, 2);

        // Push audio (240 samples = 480 bytes)
        let mut pcm = Vec::with_capacity(480);
        for _ in 0..240 {
            pcm.push(0x10);
            pcm.push(0x20);
        }
        engine.push_pcm24k(&pcm).expect("push failed");
        assert!(engine.is_playing());
        assert!(engine.ring_buffer().available_samples() > 0);

        // Instant barge-in flush!
        let t0 = std::time::Instant::now();
        engine.flush();
        let elapsed = t0.elapsed();

        // Must flush in < 10ms (typically < 50 microseconds)
        assert!(
            elapsed.as_millis() < 10,
            "flush took {:?}, must be < 10ms",
            elapsed
        );
        assert_eq!(engine.ring_buffer().available_samples(), 0);
        assert!(!engine.is_playing());

        // Subsequent callback must output pure 0.0 silence
        let mut device_output = [999.0f32; 100];
        engine.process_mock_callback_f32(&mut device_output);
        assert!(device_output.iter().all(|&x| x == 0.0));
    }

    /// Genera `ms` milisegundos de PCM16 LE mono a 24 kHz con un valor constante.
    fn pcm24k_constant(ms: usize, value: i16) -> Vec<u8> {
        let samples = 24 * ms;
        let mut pcm = Vec::with_capacity(samples * 2);
        for _ in 0..samples {
            pcm.extend_from_slice(&value.to_le_bytes());
        }
        pcm
    }

    /// Q2-01: una respuesta de Gemini Live llega en ráfaga, más rápido que el tiempo real.
    /// El gateway guarda hasta 10 s por cliente, así que 10 s deben caber enteros en el ring.
    #[test]
    fn test_push_pcm24k_ten_second_burst_is_fully_queued() {
        let engine = AudioOutputEngine::new_mock(48000, 2);
        let frame = pcm24k_constant(40, 8000);
        let mut queued = 0usize;
        for i in 0..250 {
            match engine.push_pcm24k(&frame) {
                Ok(n) => queued += n,
                Err(e) => panic!("frame {i} de una ráfaga de 10 s descartado: {e}"),
            }
        }
        assert_eq!(engine.ring_buffer().available_samples(), queued);
        // 10 s a 48 kHz, con margen por la latencia del resampler.
        assert!(
            queued >= 48000 * 10 - 64,
            "solo se encolaron {queued} muestras"
        );
    }

    /// Q2-01: si aun así el ring se llena, el descarte no puede ser silencioso.
    #[test]
    fn test_push_pcm24k_overflow_is_reported() {
        let engine = AudioOutputEngine::new_mock(48000, 2);
        let frame = pcm24k_constant(40, 8000);
        let mut queued = 0usize;
        let mut dropped = 0usize;
        // 30 s de audio sin consumidor: supera cualquier capacidad razonable.
        for _ in 0..750 {
            match engine.push_pcm24k(&frame) {
                Ok(n) => queued += n,
                Err(AudioOutError::BufferOverflow {
                    written,
                    dropped: d,
                }) => {
                    queued += written;
                    dropped += d;
                }
                Err(e) => panic!("error inesperado: {e}"),
            }
        }
        assert_eq!(engine.ring_buffer().available_samples(), queued);
        assert_eq!(queued, engine.ring_buffer().capacity());
        assert!(dropped > 0, "el desbordamiento no se reportó");
        // Todo lo convertido está contabilizado: encolado + descartado ≈ 30 s a 48 kHz.
        let total = queued + dropped;
        assert!(
            total.abs_diff(48000 * 30) <= 64,
            "encolado {queued} + descartado {dropped} != 30 s"
        );
    }

    /// Q2-03(a): un `push_pcm24k` en curso (con el converter tomado) cuando llega el
    /// `flush()` debe quedar ordenado ANTES del flush, nunca sobrevivirle.
    #[test]
    fn test_flush_serializes_with_in_flight_push() {
        let engine = Arc::new(AudioOutputEngine::new_mock(48000, 2));

        // Simula un push en curso: retiene el lock del converter.
        let guard = engine.converter.lock();

        let flusher_engine = Arc::clone(&engine);
        let flusher = std::thread::spawn(move || flusher_engine.flush());

        // Da tiempo al flush para avanzar todo lo que pueda sin el lock. Con el arreglo
        // el resultado no depende de esta espera: el flush se bloquea antes de vaciar.
        std::thread::sleep(std::time::Duration::from_millis(50));

        // El push en curso termina de escribir en el ring y suelta el lock.
        engine.ring_buffer().push_samples(&[0.5f32; 480]);
        drop(guard);

        flusher.join().expect("flusher thread panicked");
        assert_eq!(
            engine.ring_buffer().available_samples(),
            0,
            "audio anterior al barge-in sobrevivió al flush"
        );
    }

    #[test]
    fn test_waveform_bars_generation() {
        let engine = AudioOutputEngine::new_mock(48000, 2);

        // When silent, bars must be 0.0
        let bars = engine.waveform_bars(32);
        assert_eq!(bars.len(), 32);
        assert!(bars.iter().all(|&b| b == 0.0));

        // Push tone
        let mut pcm = Vec::with_capacity(480);
        for i in 0..240 {
            let t = (i as f32) / 24000.0;
            let val = ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 28000.0) as i16;
            pcm.extend_from_slice(&val.to_le_bytes());
        }
        engine.push_pcm24k(&pcm).unwrap();

        // Run callback to populate visual buffer
        let mut out = [0.0f32; 960];
        engine.process_mock_callback_f32(&mut out);

        let active_bars = engine.waveform_bars(32);
        assert_eq!(active_bars.len(), 32);
        assert!(
            active_bars.iter().any(|&b| b > 0.0),
            "expected non-zero bars during playback"
        );
        assert!(active_bars.iter().all(|&b| (0.0..=1.0).contains(&b)));

        // After flush, bars drop to zero
        engine.flush();
        let flushed_bars = engine.waveform_bars(32);
        assert!(flushed_bars.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn test_volume_control_and_mute() {
        let engine = AudioOutputEngine::new_mock(48000, 2);
        assert_eq!(engine.volume(), 1.0);
        assert!(!engine.is_muted());

        // 1. Full volume (1.0)
        let samples = [0.8f32; 100];
        engine.ring_buffer().push_samples(&samples);
        let mut out_full = [0.0f32; 200];
        engine.process_mock_callback_f32(&mut out_full);
        assert!((out_full[0] - 0.8).abs() < 1e-4);

        // 2. Halved volume (0.5)
        engine.set_volume(0.5);
        assert_eq!(engine.volume(), 0.5);
        engine.ring_buffer().push_samples(&samples);
        let mut out_half = [0.0f32; 200];
        engine.process_mock_callback_f32(&mut out_half);
        assert!(
            (out_half[0] - 0.4).abs() < 1e-4,
            "expected 0.4, got {}",
            out_half[0]
        );

        // 3. Muted (must output 0.0 silence even if volume > 0)
        engine.set_muted(true);
        assert!(engine.is_muted());
        engine.ring_buffer().push_samples(&samples);
        let mut out_muted = [999.0f32; 200];
        engine.process_mock_callback_f32(&mut out_muted);
        assert!(out_muted.iter().all(|&x| x == 0.0));

        // 4. Unmuted
        engine.set_muted(false);
        assert!(!engine.is_muted());
        engine.ring_buffer().push_samples(&samples);
        let mut out_unmuted = [0.0f32; 200];
        engine.process_mock_callback_f32(&mut out_unmuted);
        assert!((out_unmuted[0] - 0.4).abs() < 1e-4);
    }

    #[test]
    fn test_volume_clamping() {
        let engine = AudioOutputEngine::new_mock(48000, 1);
        engine.set_volume(-1.0);
        assert_eq!(engine.volume(), 0.0);

        engine.set_volume(2.5);
        assert_eq!(engine.volume(), 1.0);

        engine.set_volume(0.75);
        assert_eq!(engine.volume(), 0.75);
    }

    #[test]
    fn test_mock_callback_i16_volume() {
        let engine = AudioOutputEngine::new_mock(48000, 2);
        engine.set_volume(0.5);

        // Push 1.0 sample (max amplitude)
        let samples = [1.0f32; 10];
        engine.ring_buffer().push_samples(&samples);

        let mut out_i16 = [0i16; 20];
        engine.process_mock_callback_i16(&mut out_i16);

        // 1.0 * 0.5 = 0.5 -> ~16384 in PCM16
        assert!(
            (out_i16[0] - 16384).abs() <= 2,
            "expected ~16384, got {}",
            out_i16[0]
        );
        assert_eq!(out_i16[0], out_i16[1], "stereo L == R");

        // Test mute on i16
        engine.set_muted(true);
        engine.ring_buffer().push_samples(&samples);
        let mut out_i16_muted = [999i16; 20];
        engine.process_mock_callback_i16(&mut out_i16_muted);
        assert!(out_i16_muted.iter().all(|&x| x == 0));
    }

    #[test]
    #[ignore = "requires physical audio output device hardware"]
    fn test_real_hardware_device_stream() {
        let config = AudioOutputConfig::default();
        match AudioOutputEngine::try_new(config) {
            Ok(engine) => {
                assert!(engine.sample_rate() > 0);
                assert!(engine.channels() > 0);
                println!(
                    "Initialized real hardware device: {} (rate: {}, ch: {})",
                    engine.device_name(),
                    engine.sample_rate(),
                    engine.channels()
                );
            }
            Err(AudioOutError::NoOutputDevice) => {
                println!("No audio hardware present on headless host - ignored");
            }
            Err(e) => {
                panic!("Unexpected error querying audio hardware: {e}");
            }
        }
    }

    #[test]
    fn s16_list_output_devices_and_rebind_mock_and_test_tone() {
        // 1. Device enumeration never panics even in headless environments
        let list_res = crate::list_output_devices();
        if let Ok(devs) = &list_res {
            for dev in devs {
                assert!(!dev.name.is_empty() || !dev.id.is_empty());
            }
        }

        // 2. Mock rebind preserves ring_buffer, volume, muted, and updates device_name
        let mut engine = AudioOutputEngine::new_mock(48000, 2);
        assert!(!engine.has_stream_error());
        engine.set_volume(0.6);
        engine.set_muted(true);
        let ring_ptr_before = Arc::as_ptr(engine.ring_buffer());

        let rebound = engine
            .rebind_device(Some("Headphones (USB)".to_string()))
            .expect("mock rebind must succeed");
        assert_eq!(rebound.name, "Headphones (USB)");
        assert_eq!(engine.device_name(), "Headphones (USB)");
        assert_eq!(Arc::as_ptr(engine.ring_buffer()), ring_ptr_before);
        assert_eq!(engine.volume(), 0.6);
        assert!(engine.is_muted());
        assert!(!engine.has_stream_error());

        // 3. Rebind back to None restores mock default name
        let rebound_default = engine.rebind_device(None).expect("mock default rebind");
        assert!(rebound_default.is_default);
        assert_eq!(engine.device_name(), "Mock Audio Device");

        // 4. play_test_tone pushes 250ms (6000 @ 24kHz) Hann-windowed 440Hz sine (amp 0.35)
        engine.set_muted(false);
        engine.set_volume(1.0);
        let queued = engine.play_test_tone().expect("play_test_tone");
        // At 48kHz, 250ms is ~12000 samples (minus tiny resampler latency)
        assert!(
            (11_900..=12_100).contains(&queued),
            "expected ~12000 samples queued @ 48kHz, got {queued}"
        );
        assert!(engine.is_playing());
        let mut out = vec![0.0f32; 24_000];
        engine.process_mock_callback_f32(&mut out);
        let peak = out.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(
            peak > 0.25 && peak <= 0.36,
            "expected Hann-windowed 0.35 amplitude peak, got {peak}"
        );
    }

    #[test]
    fn s24a_unattached_engine_is_not_mock_and_attempts_real_rebind() {
        let mut engine = AudioOutputEngine::new_unattached(24_000, 2);
        assert!(
            !engine.is_mock(),
            "unattached live fallback must not pretend to be mock"
        );
        assert!(
            !engine.has_active_stream(),
            "unattached engine starts without an active CPAL stream"
        );
        let err = engine
            .rebind_device(Some("__nonexistent_device_s24a__".to_string()))
            .expect_err("real rebind on nonexistent device must error instead of faking Ok");
        assert!(
            matches!(
                err,
                AudioOutError::InvalidConfig(_) | AudioOutError::ConfigQueryFailed(_)
            ),
            "unexpected error variant: {err:?}"
        );
    }

    #[test]
    fn s24a_detach_errored_stream_isolates_old_error_flag() {
        let mut engine = AudioOutputEngine::new_mock(24_000, 2);
        let old_flag = Arc::clone(&engine.stream_error);
        old_flag.store(true, Ordering::Release);
        assert!(engine.has_stream_error());

        engine.detach_errored_stream();
        assert!(!engine.has_active_stream());
        assert!(!engine.has_stream_error());

        // A late callback from the torn-down stream writing to the old Arc must not taint the new flag.
        old_flag.store(true, Ordering::Release);
        assert!(
            !engine.has_stream_error(),
            "late error callback on detached stream must not poison current engine stream_error"
        );
    }
}
