//! Audio conversion, 24kHz -> target sample rate resampling, and channel expansion.

use orion_audio_dsp::{
    GEMINI_OUTPUT_SAMPLE_RATE, Resampler, bytes_le_to_f32_into, expand_mono_to_channels,
    expand_mono_to_channels_slice,
};

use crate::error::AudioOutError;

/// Stream converter that converts incoming 24kHz PCM i16 LE mono chunks
/// into normalized `f32` samples at the target output device sample rate.
pub struct PlaybackConverter {
    input_sample_rate: u32,
    output_sample_rate: u32,
    resampler: Resampler,
    scratch_24k: Vec<f32>,
}

impl PlaybackConverter {
    /// Creates a new `PlaybackConverter` targeting the specified output sample rate.
    ///
    /// The input format is fixed at 24000 Hz mono (Gemini Live output standard).
    pub fn new(output_sample_rate: u32) -> Result<Self, AudioOutError> {
        let resampler = Resampler::cubic(GEMINI_OUTPUT_SAMPLE_RATE, output_sample_rate)
            .map_err(|e| AudioOutError::DspError(e.to_string()))?;

        Ok(Self {
            input_sample_rate: GEMINI_OUTPUT_SAMPLE_RATE,
            output_sample_rate,
            resampler,
            scratch_24k: Vec::with_capacity(4096),
        })
    }

    /// Input sample rate in Hz (always 24000 Hz).
    #[inline]
    pub fn input_sample_rate(&self) -> u32 {
        self.input_sample_rate
    }

    /// Output sample rate in Hz.
    #[inline]
    pub fn output_sample_rate(&self) -> u32 {
        self.output_sample_rate
    }

    /// Resets the internal resampler phase and boundary history (used during barge-in `flush()`).
    pub fn reset(&mut self) {
        self.resampler.reset();
        self.scratch_24k.clear();
    }

    /// Converts raw little-endian signed 16-bit PCM bytes (24000 Hz mono)
    /// into target sample rate `f32` mono samples, appending them to `out`.
    ///
    /// Any odd trailing byte is safely ignored without panicking.
    pub fn convert_pcm24k_to_f32_into(&mut self, pcm_bytes: &[u8], out: &mut Vec<f32>) {
        self.scratch_24k.clear();
        bytes_le_to_f32_into(pcm_bytes, &mut self.scratch_24k);

        if self.scratch_24k.is_empty() {
            return;
        }

        if self.resampler.is_identity() {
            out.extend_from_slice(&self.scratch_24k);
        } else {
            self.resampler.process_into(&self.scratch_24k, out);
        }
    }

    /// Converts raw little-endian signed 16-bit PCM bytes (24000 Hz mono)
    /// into a newly allocated `Vec<f32>` at the target sample rate.
    pub fn convert_pcm24k_to_f32(&mut self, pcm_bytes: &[u8]) -> Vec<f32> {
        let mut out = Vec::with_capacity(pcm_bytes.len());
        self.convert_pcm24k_to_f32_into(pcm_bytes, &mut out);
        out
    }

    /// Helper to expand mono `f32` samples into interleaved multi-channel format
    /// (e.g. duplicating mono to stereo Left and Right channels).
    #[inline]
    pub fn expand_to_channels(mono: &[f32], channels: u16) -> Vec<f32> {
        expand_mono_to_channels(mono, channels as usize)
    }

    /// Zero-allocation helper to expand mono `f32` samples into an existing interleaved output slice.
    #[inline]
    pub fn expand_to_channels_slice(mono: &[f32], channels: u16, out: &mut [f32]) -> usize {
        expand_mono_to_channels_slice(mono, channels as usize, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_converter_24k_to_48k_stereo_expansion() {
        let mut converter = PlaybackConverter::new(48000).expect("failed to create converter");

        // 24000 Hz sine wave: 240 samples = 10ms of 1000 Hz tone
        let mut pcm_bytes = Vec::with_capacity(240 * 2);
        for i in 0..240 {
            let t = (i as f32) / 24000.0;
            let sample = (2.0 * std::f32::consts::PI * 1000.0 * t).sin();
            let pcm = (sample * 30000.0) as i16;
            pcm_bytes.extend_from_slice(&pcm.to_le_bytes());
        }

        let mono_48k = converter.convert_pcm24k_to_f32(&pcm_bytes);
        // Ratio 48000/24000 = 2x upsampling -> ~476..480 samples (2-4 boundary samples preserved in history)
        assert!(
            (mono_48k.len() as isize - 480).abs() <= 6,
            "expected ~480 samples, got {}",
            mono_48k.len()
        );

        // Expand to stereo
        let stereo = PlaybackConverter::expand_to_channels(&mono_48k, 2);
        assert_eq!(stereo.len(), mono_48k.len() * 2);

        // Verify Left == Right across all frames
        for frame in 0..mono_48k.len() {
            let left = stereo[frame * 2];
            let right = stereo[frame * 2 + 1];
            assert_eq!(left, right, "Stereo Left and Right must match identically");
            assert_eq!(left, mono_48k[frame]);
        }
    }

    #[test]
    fn test_converter_odd_bytes_safety() {
        let mut converter = PlaybackConverter::new(48000).expect("failed to create converter");
        // 21 bytes: 10 samples (20 bytes) + 1 trailing odd byte (0x99)
        let mut pcm_bytes = Vec::with_capacity(21);
        for i in 0..10 {
            let pcm = (i as i16) * 1000;
            pcm_bytes.extend_from_slice(&pcm.to_le_bytes());
        }
        pcm_bytes.push(0x99); // Trailing odd byte

        let res = converter.convert_pcm24k_to_f32(&pcm_bytes);
        // Should safely ignore the odd trailing byte and resample valid frames
        assert!(!res.is_empty());
    }

    #[test]
    fn test_converter_24k_to_44k1() {
        let mut converter = PlaybackConverter::new(44100).expect("failed to create converter");
        let pcm_bytes = vec![0u8; 480]; // 240 samples @ 24k = 10ms
        let out = converter.convert_pcm24k_to_f32(&pcm_bytes);
        // 240 * (44100 / 24000) = 441 samples (~438..441 with boundary history)
        assert!(
            (out.len() as isize - 441).abs() <= 6,
            "expected ~441 samples, got {}",
            out.len()
        );
    }
}
