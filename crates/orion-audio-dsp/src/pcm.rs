//! PCM conversions, byte packing/unpacking, and multi-channel downmixing/expansion.
//!
//! Provides zero-allocation slice and buffer operations along with convenient `Vec` constructors.
//! All operations guarantee saturation clamping without integer overflow or wrapping.

use crate::sanitize_sample;

/// Scale factor to convert signed 16-bit PCM to normalized `f32` in `[-1.0, 1.0]`.
pub const PCM16_TO_F32_FACTOR: f32 = 1.0 / 32768.0;

/// Converts a single `f32` sample in `[-1.0, 1.0]` to signed 16-bit PCM (`-32768..=32767`).
///
/// Overdriven values (> 1.0 or < -1.0) and non-finite values are safely clamped
/// without wrapping or panics.
#[inline]
pub fn f32_to_pcm16(sample: f32) -> i16 {
    let clean = sanitize_sample(sample).clamp(-1.0, 1.0);
    if clean >= 1.0 {
        i16::MAX
    } else if clean <= -1.0 {
        i16::MIN
    } else if clean >= 0.0 {
        (clean * 32767.0 + 0.5) as i16
    } else {
        (clean * 32768.0 - 0.5) as i16
    }
}

/// Converts a single signed 16-bit PCM sample to a normalized `f32` in `[-1.0, 1.0]`.
#[inline]
pub fn pcm16_to_f32(sample: i16) -> f32 {
    if sample < 0 {
        sample as f32 / 32768.0
    } else {
        sample as f32 / 32767.0
    }
}

/// Decodes little-endian 16-bit signed PCM byte slice into pre-allocated `f32` slice.
///
/// Any odd trailing byte is safely ignored without panicking.
/// Returns the number of `f32` samples written to `out`.
#[inline]
pub fn bytes_le_to_f32_slice(bytes: &[u8], out: &mut [f32]) -> usize {
    let sample_count = (bytes.len() / 2).min(out.len());
    for i in 0..sample_count {
        let b0 = bytes[i * 2];
        let b1 = bytes[i * 2 + 1];
        let pcm = i16::from_le_bytes([b0, b1]);
        out[i] = pcm16_to_f32(pcm);
    }
    sample_count
}

/// Decodes little-endian 16-bit signed PCM byte slice, appending to `out: &mut Vec<f32>`.
///
/// Any odd trailing byte is safely ignored.
pub fn bytes_le_to_f32_into(bytes: &[u8], out: &mut Vec<f32>) {
    let num_samples = bytes.len() / 2;
    out.reserve(num_samples);
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for chunk in bytes.chunks_exact(2) {
        let pcm = i16::from_le_bytes([chunk[0], chunk[1]]);
        out.push(pcm16_to_f32(pcm));
    }
}

/// Decodes little-endian 16-bit signed PCM byte slice into a newly allocated `Vec<f32>`.
///
/// Any odd trailing byte is safely ignored.
pub fn bytes_le_to_f32(bytes: &[u8]) -> Vec<f32> {
    let mut out = Vec::with_capacity(bytes.len() / 2);
    bytes_le_to_f32_into(bytes, &mut out);
    out
}

/// Encodes `f32` audio samples into little-endian 16-bit signed PCM byte slice.
///
/// Applies saturation clamping (`[-1.0, 1.0]`) to each sample.
/// Returns the number of bytes written to `out` (always an even number).
#[inline]
pub fn f32_to_pcm16_le_bytes_slice(samples: &[f32], out: &mut [u8]) -> usize {
    let sample_count = samples.len().min(out.len() / 2);
    for i in 0..sample_count {
        let pcm = f32_to_pcm16(samples[i]);
        let le = pcm.to_le_bytes();
        out[i * 2] = le[0];
        out[i * 2 + 1] = le[1];
    }
    sample_count * 2
}

/// Encodes `f32` audio samples, appending little-endian 16-bit signed PCM bytes to `out: &mut Vec<u8>`.
///
/// Applies saturation clamping (`[-1.0, 1.0]`) to each sample.
pub fn f32_to_pcm16_le_bytes_into(samples: &[f32], out: &mut Vec<u8>) {
    out.reserve(samples.len() * 2);
    for &sample in samples {
        let pcm = f32_to_pcm16(sample);
        out.extend_from_slice(&pcm.to_le_bytes());
    }
}

/// Encodes `f32` audio samples into a newly allocated `Vec<u8>` of little-endian 16-bit PCM bytes.
///
/// Applies saturation clamping (`[-1.0, 1.0]`) to each sample.
pub fn f32_to_pcm16_le_bytes(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    f32_to_pcm16_le_bytes_into(samples, &mut out);
    out
}

/// Downmixes multi-channel interleaved `f32` audio into mono `out: &mut [f32]`.
///
/// If `channels == 1`, copies each sample (sanitized and clamped, like the multi-channel path).
/// If `channels > 1`, averages each frame's channels: `sum / channels`.
/// If `channels == 0`, writes nothing and returns 0.
/// Returns the number of mono samples written to `out`.
pub fn downmix_to_mono_slice(interleaved: &[f32], channels: usize, out: &mut [f32]) -> usize {
    if channels == 0 || interleaved.is_empty() {
        return 0;
    }
    let frames = (interleaved.len() / channels).min(out.len());
    if channels == 1 {
        for (o, &s) in out[..frames].iter_mut().zip(&interleaved[..frames]) {
            *o = sanitize_sample(s).clamp(-1.0, 1.0);
        }
        return frames;
    }

    let inv_ch = 1.0 / (channels as f32);
    for (frame, out_sample) in out.iter_mut().enumerate().take(frames) {
        let base = frame * channels;
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let s = interleaved[base + ch];
            sum += sanitize_sample(s);
        }
        *out_sample = (sum * inv_ch).clamp(-1.0, 1.0);
    }
    frames
}

/// Downmixes multi-channel interleaved `f32` audio, appending mono samples to `out: &mut Vec<f32>`.
pub fn downmix_to_mono_into(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels == 0 || interleaved.is_empty() {
        return;
    }
    let frames = interleaved.len() / channels;
    out.reserve(frames);

    if channels == 1 {
        out.extend(
            interleaved[..frames]
                .iter()
                .map(|&s| sanitize_sample(s).clamp(-1.0, 1.0)),
        );
        return;
    }

    let inv_ch = 1.0 / (channels as f32);
    for frame in 0..frames {
        let base = frame * channels;
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let s = interleaved[base + ch];
            sum += sanitize_sample(s);
        }
        out.push((sum * inv_ch).clamp(-1.0, 1.0));
    }
}

/// Downmixes multi-channel interleaved `f32` audio into a newly allocated `Vec<f32>`.
pub fn downmix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(interleaved.len() / channels);
    downmix_to_mono_into(interleaved, channels, &mut out);
    out
}

/// Expands mono `f32` audio into interleaved multi-channel `out: &mut [f32]`.
///
/// Repeats each mono sample across `channels` slots.
/// If `channels == 0`, writes nothing and returns 0.
/// Returns the number of interleaved samples written to `out`.
pub fn expand_mono_to_channels_slice(mono: &[f32], channels: usize, out: &mut [f32]) -> usize {
    if channels == 0 || mono.is_empty() {
        return 0;
    }
    let frames = mono.len().min(out.len() / channels);
    for (frame, &mono_sample) in mono.iter().enumerate().take(frames) {
        let s = sanitize_sample(mono_sample);
        let base = frame * channels;
        for ch in 0..channels {
            out[base + ch] = s;
        }
    }
    frames * channels
}

/// Expands mono `f32` audio into interleaved multi-channel samples in `out: &mut Vec<f32>`.
pub fn expand_mono_to_channels_into(mono: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels == 0 || mono.is_empty() {
        return;
    }
    out.reserve(mono.len() * channels);
    for &sample in mono {
        let s = sanitize_sample(sample);
        for _ in 0..channels {
            out.push(s);
        }
    }
}

/// Expands mono `f32` audio into a newly allocated interleaved multi-channel `Vec<f32>`.
pub fn expand_mono_to_channels(mono: &[f32], channels: usize) -> Vec<f32> {
    if channels == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(mono.len() * channels);
    expand_mono_to_channels_into(mono, channels, &mut out);
    out
}

/// Downmixes interleaved stereo (2-channel) `f32` audio into mono `out: &mut [f32]`.
///
/// Averages left and right channels: `(L + R) * 0.5`.
/// Returns the number of mono samples written to `out`.
pub fn downmix_stereo_to_mono_slice(stereo: &[f32], out: &mut [f32]) -> usize {
    let frames = (stereo.len() / 2).min(out.len());
    for frame in 0..frames {
        let left = sanitize_sample(stereo[frame * 2]);
        let right = sanitize_sample(stereo[frame * 2 + 1]);
        out[frame] = ((left + right) * 0.5).clamp(-1.0, 1.0);
    }
    frames
}

/// Downmixes interleaved stereo (2-channel) `f32` audio, appending mono samples to `out: &mut Vec<f32>`.
pub fn downmix_stereo_to_mono_into(stereo: &[f32], out: &mut Vec<f32>) {
    let frames = stereo.len() / 2;
    out.reserve(frames);
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for chunk in stereo.chunks_exact(2) {
        let left = sanitize_sample(chunk[0]);
        let right = sanitize_sample(chunk[1]);
        out.push(((left + right) * 0.5).clamp(-1.0, 1.0));
    }
}

/// Downmixes interleaved stereo (2-channel) `f32` audio into a newly allocated `Vec<f32>`.
pub fn downmix_stereo_to_mono(stereo: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(stereo.len() / 2);
    downmix_stereo_to_mono_into(stereo, &mut out);
    out
}

/// Decodes a slice of signed 16-bit PCM samples into a pre-allocated `f32` slice.
///
/// Returns the number of samples converted.
#[inline]
pub fn pcm16_to_f32_slice(pcm: &[i16], out: &mut [f32]) -> usize {
    let count = pcm.len().min(out.len());
    for i in 0..count {
        out[i] = pcm16_to_f32(pcm[i]);
    }
    count
}

/// Decodes a slice of signed 16-bit PCM samples, appending to `out: &mut Vec<f32>`.
pub fn pcm16_to_f32_into(pcm: &[i16], out: &mut Vec<f32>) {
    out.reserve(pcm.len());
    for &sample in pcm {
        out.push(pcm16_to_f32(sample));
    }
}

/// Decodes a slice of signed 16-bit PCM samples into a newly allocated `Vec<f32>`.
pub fn pcm16_to_f32_vec(pcm: &[i16]) -> Vec<f32> {
    let mut out = Vec::with_capacity(pcm.len());
    pcm16_to_f32_into(pcm, &mut out);
    out
}

/// Encodes normalized `f32` audio samples into a pre-allocated `i16` PCM slice.
///
/// Applies saturation clamping (`[-1.0, 1.0]`) to each sample.
/// Returns the number of samples converted.
#[inline]
pub fn f32_to_pcm16_slice(samples: &[f32], out: &mut [i16]) -> usize {
    let count = samples.len().min(out.len());
    for i in 0..count {
        out[i] = f32_to_pcm16(samples[i]);
    }
    count
}

/// Encodes normalized `f32` audio samples, appending `i16` PCM samples to `out: &mut Vec<i16>`.
pub fn f32_to_pcm16_into(samples: &[f32], out: &mut Vec<i16>) {
    out.reserve(samples.len());
    for &sample in samples {
        out.push(f32_to_pcm16(sample));
    }
}

/// Encodes normalized `f32` audio samples into a newly allocated `Vec<i16>`.
pub fn f32_to_pcm16_vec(samples: &[f32]) -> Vec<i16> {
    let mut out = Vec::with_capacity(samples.len());
    f32_to_pcm16_into(samples, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pcm16_clamping_and_saturation() {
        assert_eq!(f32_to_pcm16(1.0), 32767);
        assert_eq!(f32_to_pcm16(1.5), 32767);
        assert_eq!(f32_to_pcm16(100.0), 32767);
        assert_eq!(f32_to_pcm16(f32::INFINITY), 0);
        assert_eq!(f32_to_pcm16(f32::NAN), 0);

        assert_eq!(f32_to_pcm16(-1.0), -32768);
        assert_eq!(f32_to_pcm16(-1.5), -32768);
        assert_eq!(f32_to_pcm16(-100.0), -32768);
        assert_eq!(f32_to_pcm16(f32::NEG_INFINITY), 0);

        assert_eq!(f32_to_pcm16(0.0), 0);
    }

    #[test]
    fn test_bytes_le_roundtrip() {
        let original = vec![0.0f32, 0.5, -0.5, 1.0, -1.0];
        let bytes = f32_to_pcm16_le_bytes(&original);
        assert_eq!(bytes.len(), original.len() * 2);

        let decoded = bytes_le_to_f32(&bytes);
        assert_eq!(decoded.len(), original.len());
        for (orig, dec) in original.iter().zip(decoded.iter()) {
            assert!((orig - dec).abs() < 0.001, "diff: {orig} vs {dec}");
        }
    }

    #[test]
    fn test_odd_byte_length_safe_handling() {
        let mut bytes = vec![0x00, 0x00, 0x00, 0x40]; // 2 samples: 0, 16384 (approx 0.5)
        bytes.push(0x7F); // 5 bytes (odd trailing byte)

        let decoded = bytes_le_to_f32(&bytes);
        assert_eq!(decoded.len(), 2);
        assert!((decoded[0] - 0.0).abs() < 1e-4);
        assert!((decoded[1] - 0.5).abs() < 1e-3);

        let mut out_slice = [0.0f32; 10];
        let written = bytes_le_to_f32_slice(&bytes, &mut out_slice);
        assert_eq!(written, 2);
    }

    #[test]
    fn test_empty_slice_safety() {
        assert!(bytes_le_to_f32(&[]).is_empty());
        assert!(f32_to_pcm16_le_bytes(&[]).is_empty());
        assert_eq!(bytes_le_to_f32_slice(&[], &mut []), 0);
        assert_eq!(f32_to_pcm16_le_bytes_slice(&[], &mut []), 0);
        assert!(downmix_to_mono(&[], 2).is_empty());
        assert!(downmix_to_mono(&[1.0, 2.0], 0).is_empty());
        assert!(expand_mono_to_channels(&[], 2).is_empty());
        assert!(expand_mono_to_channels(&[1.0], 0).is_empty());
    }

    #[test]
    fn test_downmix_to_mono() {
        // Stereo: L=1.0, R=-1.0 -> 0.0. L=0.5, R=0.5 -> 0.5.
        let stereo = vec![1.0, -1.0, 0.5, 0.5, 0.8, 0.2];
        let mono = downmix_to_mono(&stereo, 2);
        assert_eq!(mono.len(), 3);
        assert!((mono[0] - 0.0).abs() < 1e-5);
        assert!((mono[1] - 0.5).abs() < 1e-5);
        assert!((mono[2] - 0.5).abs() < 1e-5);

        // In-place slice
        let mut out = [0.0f32; 3];
        let count = downmix_to_mono_slice(&stereo, 2, &mut out);
        assert_eq!(count, 3);
        assert!((out[1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn test_expand_mono_to_channels() {
        let mono = vec![0.25, 0.75];
        let stereo = expand_mono_to_channels(&mono, 2);
        assert_eq!(stereo, vec![0.25, 0.25, 0.75, 0.75]);

        let quad = expand_mono_to_channels(&mono, 4);
        assert_eq!(quad, vec![0.25, 0.25, 0.25, 0.25, 0.75, 0.75, 0.75, 0.75]);
    }

    #[test]
    fn test_pcm16_bit_accurate_limits_and_special_values() {
        // Bit-accurate limit +1.0 -> 32767 (0x7FFF) -> LE bytes [0xFF, 0x7F]
        assert_eq!(f32_to_pcm16(1.0), 32767);
        assert_eq!(32767i16.to_le_bytes(), [0xFF, 0x7F]);
        let le_max = f32_to_pcm16_le_bytes(&[1.0]);
        assert_eq!(le_max, vec![0xFF, 0x7F]);

        // Bit-accurate limit -1.0 -> -32768 (0x8000) -> LE bytes [0x00, 0x80]
        assert_eq!(f32_to_pcm16(-1.0), -32768);
        assert_eq!((-32768i16).to_le_bytes(), [0x00, 0x80]);
        let le_min = f32_to_pcm16_le_bytes(&[-1.0]);
        assert_eq!(le_min, vec![0x00, 0x80]);

        // Bit-accurate silence 0.0 -> 0 -> LE bytes [0x00, 0x00]
        assert_eq!(f32_to_pcm16(0.0), 0);
        let le_silence = f32_to_pcm16_le_bytes(&[0.0]);
        assert_eq!(le_silence, vec![0x00, 0x00]);

        // Non-finite values (NaN, +inf, -inf) sanitize to silence (0)
        assert_eq!(f32_to_pcm16(f32::NAN), 0);
        assert_eq!(f32_to_pcm16(f32::INFINITY), 0);
        assert_eq!(f32_to_pcm16(f32::NEG_INFINITY), 0);
        let le_nan = f32_to_pcm16_le_bytes(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
        assert_eq!(le_nan, vec![0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);

        // Exact decoding of canonical limits
        assert_eq!(pcm16_to_f32(32767), 1.0);
        assert_eq!(pcm16_to_f32(-32768), -1.0);
        assert_eq!(pcm16_to_f32(0), 0.0);

        // Bit-accurate decode from raw LE bytes
        let decoded_limits = bytes_le_to_f32(&[0xFF, 0x7F, 0x00, 0x80, 0x00, 0x00]);
        assert_eq!(decoded_limits.len(), 3);
        assert_eq!(decoded_limits[0], 1.0);
        assert_eq!(decoded_limits[1], -1.0);
        assert_eq!(decoded_limits[2], 0.0);

        // Clamping of overdriven values
        assert_eq!(f32_to_pcm16(1.0001), 32767);
        assert_eq!(f32_to_pcm16(50.0), 32767);
        assert_eq!(f32_to_pcm16(-1.0001), -32768);
        assert_eq!(f32_to_pcm16(-50.0), -32768);

        // Known intermediate values: 0.5 -> 16384 (0x4000), -0.5 -> -16384 (0xC000)
        assert_eq!(f32_to_pcm16(0.5), 16384);
        assert_eq!(16384i16.to_le_bytes(), [0x00, 0x40]);
        assert_eq!(f32_to_pcm16(-0.5), -16384);
        assert_eq!((-16384i16).to_le_bytes(), [0x00, 0xC0]);
    }

    #[test]
    fn test_pcm16_slice_conversions() {
        let f32_vals = vec![0.0, 1.0, -1.0, 0.5, -0.5];
        let pcm_vec = f32_to_pcm16_vec(&f32_vals);
        assert_eq!(pcm_vec, vec![0, 32767, -32768, 16384, -16384]);

        let mut pcm_buf = [0i16; 5];
        let count = f32_to_pcm16_slice(&f32_vals, &mut pcm_buf);
        assert_eq!(count, 5);
        assert_eq!(pcm_buf, [0, 32767, -32768, 16384, -16384]);

        let roundtrip_f32 = pcm16_to_f32_vec(&pcm_vec);
        assert_eq!(roundtrip_f32[0], 0.0);
        assert_eq!(roundtrip_f32[1], 1.0);
        assert_eq!(roundtrip_f32[2], -1.0);
        assert!((roundtrip_f32[3] - 0.5).abs() < 1e-4);
        assert!((roundtrip_f32[4] - (-0.5)).abs() < 1e-4);

        let mut f32_buf = [0.0f32; 5];
        let dec_count = pcm16_to_f32_slice(&pcm_buf, &mut f32_buf);
        assert_eq!(dec_count, 5);
        assert_eq!(f32_buf[1], 1.0);
    }

    #[test]
    fn test_stereo_downmix_specialized() {
        // [L, R, L, R]
        let stereo = vec![0.5, 0.5, 1.0, -1.0, -0.8, -0.2, f32::NAN, 0.6];
        let mono = downmix_stereo_to_mono(&stereo);
        assert_eq!(mono.len(), 4);
        assert!((mono[0] - 0.5).abs() < 1e-5);
        assert!((mono[1] - 0.0).abs() < 1e-5); // Phase cancellation
        assert!((mono[2] - (-0.5)).abs() < 1e-5);
        assert!((mono[3] - 0.3).abs() < 1e-5); // NaN sanitized to 0.0 + 0.6 / 2 = 0.3

        let mut out = [0.0f32; 4];
        let written = downmix_stereo_to_mono_slice(&stereo, &mut out);
        assert_eq!(written, 4);
        assert_eq!(out, mono.as_slice());
    }

    /// Q2-22(a): con un solo canal también se sanea y se satura, igual que con varios.
    #[test]
    fn test_downmix_mono_sanitizes_and_clamps() {
        let input = [f32::NAN, 2.0, -3.0, f32::INFINITY, 0.25];
        let expected = [0.0, 1.0, -1.0, 0.0, 0.25];

        let mut out = [9.0f32; 5];
        assert_eq!(downmix_to_mono_slice(&input, 1, &mut out), 5);
        assert_eq!(out, expected);

        let mut v = Vec::new();
        downmix_to_mono_into(&input, 1, &mut v);
        assert_eq!(v, expected);
    }
}
