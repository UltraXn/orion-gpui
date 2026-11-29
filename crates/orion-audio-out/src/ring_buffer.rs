//! Lock-free audio playback ring buffer: one producer, one consumer, `flush()` from any thread.
//!
//! Concurrency contract:
//! - **One producer** (`push_samples` / `push_samples_overwrite`). `AudioOutputEngine`
//!   serializes its producers through the converter lock.
//! - **One consumer** (`pop_samples`), normally the real-time audio callback. It is
//!   wait-free: no locks, no retry loops, no allocation.
//! - **`flush()` may be called from any thread**, concurrently with both.
//!
//! `read_pos` only ever moves forward. `flush()` and `push_samples_overwrite()` advance it
//! with `fetch_max`; the consumer commits each read with a single `compare_exchange`. If a
//! flush moved `read_pos` while the consumer was copying samples, the commit fails and the
//! consumer outputs silence for that callback instead of playing audio the flush discarded
//! (or moving `read_pos` back and resurrecting it). `flush()` is O(1) whatever the capacity.

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// Default capacity for playback ring buffer (524,288 samples, ~10.9 s at 48 kHz mono).
///
/// Gemini Live produces speech faster than real time and `voice_gateway.py` buffers up
/// to 10 s per client, so the ring must hold a whole burst. `AudioOutputEngine` also
/// enforces a minimum of [`crate::engine::MIN_RING_BUFFER_SECONDS`] at the device rate.
pub const DEFAULT_RING_BUFFER_CAPACITY: usize = 1 << 19;

/// Lock-free audio playback ring buffer (SPSC + `flush()` from any thread).
pub struct AudioRingBuffer {
    buffer: Box<[AtomicU32]>,
    capacity: usize,
    mask: usize,
    write_pos: AtomicUsize,
    read_pos: AtomicUsize,
    generation: AtomicU64,
}

impl AudioRingBuffer {
    /// Creates a new `AudioRingBuffer` with at least `min_capacity` samples.
    ///
    /// The capacity is rounded up to the next power of two for fast bitwise wrapping.
    pub fn new(min_capacity: usize) -> Self {
        let cap = min_capacity.max(256).next_power_of_two();
        let mut storage = Vec::with_capacity(cap);
        for _ in 0..cap {
            storage.push(AtomicU32::new(0));
        }

        Self {
            buffer: storage.into_boxed_slice(),
            capacity: cap,
            mask: cap - 1,
            write_pos: AtomicUsize::new(0),
            read_pos: AtomicUsize::new(0),
            generation: AtomicU64::new(0),
        }
    }

    /// Creates a ring buffer with default capacity ([`DEFAULT_RING_BUFFER_CAPACITY`]).
    pub fn default_capacity() -> Self {
        Self::new(DEFAULT_RING_BUFFER_CAPACITY)
    }

    /// Total capacity of the ring buffer in samples.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Current generation counter. Incremented on every `flush()` call.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Number of queued samples currently available to be read.
    #[inline]
    pub fn available_samples(&self) -> usize {
        let w = self.write_pos.load(Ordering::Acquire);
        let r = self.read_pos.load(Ordering::Acquire);
        w.saturating_sub(r)
    }

    /// Space remaining in the buffer before it is full.
    #[inline]
    pub fn available_write_space(&self) -> usize {
        let occupied = self.available_samples();
        self.capacity.saturating_sub(occupied)
    }

    /// Returns `true` if the ring buffer contains no queued samples.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.available_samples() == 0
    }

    /// Pushes `samples` into the ring buffer up to the available write space.
    ///
    /// Returns the number of samples actually written; the caller must treat
    /// `samples.len() - written` as dropped. Producer side only (single producer).
    pub fn push_samples(&self, samples: &[f32]) -> usize {
        if samples.is_empty() {
            return 0;
        }

        let w = self.write_pos.load(Ordering::Relaxed);
        let r = self.read_pos.load(Ordering::Acquire);
        let occupied = w.saturating_sub(r);
        let space = self.capacity.saturating_sub(occupied);

        let to_write = samples.len().min(space);
        for (i, &s) in samples[..to_write].iter().enumerate() {
            let clean = if s.is_finite() { s } else { 0.0 };
            let idx = (w + i) & self.mask;
            self.buffer[idx].store(clean.to_bits(), Ordering::Release);
        }

        self.write_pos.store(w + to_write, Ordering::Release);
        to_write
    }

    /// Pushes `samples`, discarding the oldest queued samples if space is exhausted.
    ///
    /// Stores all `samples` (only the newest `capacity` if the input is larger).
    /// Producer side only. Safe with a concurrent consumer: the discard advances
    /// `read_pos` with `fetch_max`, so a consumer that was copying the discarded region
    /// fails its commit and outputs silence instead of overwritten samples.
    pub fn push_samples_overwrite(&self, samples: &[f32]) -> usize {
        if samples.is_empty() {
            return 0;
        }

        let slice = if samples.len() > self.capacity {
            &samples[samples.len() - self.capacity..]
        } else {
            samples
        };

        let w = self.write_pos.load(Ordering::Relaxed);
        let r = self.read_pos.load(Ordering::Acquire);
        let free = self.capacity.saturating_sub(w.saturating_sub(r));
        let needed = slice.len();

        if needed > free {
            // Never moves backwards, even if a concurrent flush already went further.
            self.read_pos
                .fetch_max(w + needed - self.capacity, Ordering::AcqRel);
        }

        for (i, &s) in slice.iter().enumerate() {
            let clean = if s.is_finite() { s } else { 0.0 };
            let idx = (w + i) & self.mask;
            self.buffer[idx].store(clean.to_bits(), Ordering::Release);
        }

        self.write_pos.store(w + needed, Ordering::Release);
        needed
    }

    /// Wait-free pop for the audio callback thread (single consumer).
    ///
    /// Reads up to `out.len()` samples into `out`. If the buffer has fewer samples
    /// than requested (or is empty), the remainder of `out` is cleanly padded with
    /// `0.0` (silence) to eliminate audio clicks, pops, crackles, or panics.
    ///
    /// If a concurrent `flush()` discarded the region being read, all of `out` is
    /// silenced and `0` is returned: that audio predates the barge-in.
    ///
    /// Returns the number of real queued samples retrieved (non-padded).
    pub fn pop_samples(&self, out: &mut [f32]) -> usize {
        if out.is_empty() {
            return 0;
        }

        let r = self.read_pos.load(Ordering::Acquire);
        let w = self.write_pos.load(Ordering::Acquire);
        let available = w.saturating_sub(r);

        let to_read = out.len().min(available);
        for (i, slot) in out[..to_read].iter_mut().enumerate() {
            let idx = (r + i) & self.mask;
            let bits = self.buffer[idx].load(Ordering::Acquire);
            *slot = f32::from_bits(bits);
        }

        // Clean underrun: fill remaining output with silence
        if to_read < out.len() {
            out[to_read..].fill(0.0);
        }

        // Single attempt (wait-free). Failure means `flush()` or an overwrite advanced
        // `read_pos` meanwhile: what we copied was discarded and may already be partially
        // overwritten by newer samples, so it must not be played.
        if to_read > 0
            && self
                .read_pos
                .compare_exchange(r, r + to_read, Ordering::AcqRel, Ordering::Relaxed)
                .is_err()
        {
            out.fill(0.0);
            return 0;
        }

        to_read
    }

    /// Instantaneous barge-in `flush()`, callable from any thread.
    ///
    /// Discards every sample queued so far:
    /// 1. Increments the `generation` counter.
    /// 2. Advances `read_pos` to the current `write_pos` with `fetch_max`, so a
    ///    concurrent consumer can never move it back (see the module docs).
    ///
    /// O(1), no zeroing pass. A push already in flight on the producer thread may land
    /// right after the flush; `AudioOutputEngine::flush` serializes against its producer.
    pub fn flush(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let w = self.write_pos.load(Ordering::Acquire);
        self.read_pos.fetch_max(w, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_push_pop_basic() {
        let rb = AudioRingBuffer::new(1024);
        assert_eq!(rb.capacity(), 1024);
        assert_eq!(rb.available_samples(), 0);
        assert!(rb.is_empty());

        let input = [0.1f32, 0.2, 0.3, 0.4, 0.5];
        let written = rb.push_samples(&input);
        assert_eq!(written, 5);
        assert_eq!(rb.available_samples(), 5);
        assert!(!rb.is_empty());

        let mut output = [0.0f32; 5];
        let read = rb.pop_samples(&mut output);
        assert_eq!(read, 5);
        assert_eq!(output, input);
        assert_eq!(rb.available_samples(), 0);
        assert!(rb.is_empty());
    }

    #[test]
    fn test_ring_buffer_underrun_silence() {
        let rb = AudioRingBuffer::new(256);
        let input = [0.5f32, -0.5];
        rb.push_samples(&input);

        let mut output = [999.0f32; 6];
        let read = rb.pop_samples(&mut output);

        assert_eq!(read, 2);
        assert_eq!(output[0], 0.5);
        assert_eq!(output[1], -0.5);
        // Underrun positions must be 0.0 silence
        assert_eq!(output[2], 0.0);
        assert_eq!(output[3], 0.0);
        assert_eq!(output[4], 0.0);
        assert_eq!(output[5], 0.0);
    }

    #[test]
    fn test_ring_buffer_instant_flush() {
        let rb = AudioRingBuffer::new(1024);
        let samples: Vec<f32> = (0..500).map(|i| (i as f32) / 500.0).collect();
        rb.push_samples(&samples);
        assert_eq!(rb.available_samples(), 500);

        let gen_before = rb.generation();
        rb.flush();
        let gen_after = rb.generation();

        assert_eq!(gen_after, gen_before + 1);
        assert_eq!(rb.available_samples(), 0);
        assert!(rb.is_empty());

        // Subsequent pop must be pure silence
        let mut out = [1.0f32; 100];
        let read = rb.pop_samples(&mut out);
        assert_eq!(read, 0);
        assert!(out.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn test_ring_buffer_wraparound() {
        let cap = 512;
        let rb = AudioRingBuffer::new(cap);
        let chunk = [0.75f32; 100];

        // Push and pop multiple times past capacity boundary
        for _ in 0..20 {
            let written = rb.push_samples(&chunk);
            assert_eq!(written, 100);

            let mut out = [0.0f32; 100];
            let read = rb.pop_samples(&mut out);
            assert_eq!(read, 100);
            assert!(out.iter().all(|&x| x == 0.75));
        }
    }

    #[test]
    fn test_ring_buffer_overflow() {
        let cap = 256;
        let rb = AudioRingBuffer::new(cap);
        assert_eq!(rb.capacity(), cap);

        // Fill buffer to full capacity
        let initial_data: Vec<f32> = (0..cap).map(|i| i as f32).collect();
        let written = rb.push_samples(&initial_data);
        assert_eq!(written, cap);
        assert_eq!(rb.available_samples(), cap);
        assert_eq!(rb.available_write_space(), 0);

        // push_samples should not overflow: writes 0 samples when full
        let extra = [999.0f32; 32];
        let extra_written = rb.push_samples(&extra);
        assert_eq!(extra_written, 0);
        assert_eq!(rb.available_samples(), cap);

        // push_samples_overwrite should discard oldest samples and keep newest
        let overwrite_data = [777.0f32; 32];
        let over_written = rb.push_samples_overwrite(&overwrite_data);
        assert_eq!(over_written, 32);
        assert_eq!(rb.available_samples(), cap);

        // Read all samples: oldest 32 (0..32) should be gone, 32..256 remain, then thirty-two 777.0s
        let mut out = vec![0.0f32; cap];
        let read = rb.pop_samples(&mut out);
        assert_eq!(read, cap);
        assert_eq!(out[0], 32.0);
        assert_eq!(out[cap - 33], 255.0);
        assert!(out[cap - 32..].iter().all(|&x| x == 777.0));

        // push_samples_overwrite when input size > capacity
        let huge_data: Vec<f32> = (0..cap * 2).map(|i| (i + 1000) as f32).collect();
        let huge_written = rb.push_samples_overwrite(&huge_data);
        assert_eq!(huge_written, cap);
        assert_eq!(rb.available_samples(), cap);

        let mut huge_out = vec![0.0f32; cap];
        let huge_read = rb.pop_samples(&mut huge_out);
        assert_eq!(huge_read, cap);
        // Should contain the last `cap` elements of huge_data
        let expected_start = (cap + 1000) as f32;
        assert_eq!(huge_out[0], expected_start);
        assert_eq!(huge_out[cap - 1], (cap * 2 - 1 + 1000) as f32);
    }

    /// Q2-02 / Q2-21: escritor con muestras crecientes, lector (callback) y `flush()`
    /// concurrentes. Invariantes que el diseño debe garantizar (no dependen del tiempo):
    /// - `read_pos` nunca retrocede (un `flush()` no puede deshacerse);
    /// - la secuencia leída es estrictamente creciente (sin repeticiones ni saltos atrás);
    /// - un `pop` que empieza después de que un `flush()` terminó no devuelve audio
    ///   anterior a ese flush.
    #[test]
    fn test_ring_buffer_flush_concurrent_never_rewinds() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        use std::thread;

        // Los valores son `posición + 1` como f32: exactos hasta 2^24.
        const MAX_SAMPLES: usize = 15_000_000;
        const FLUSHES: usize = 100_000;

        let rb = Arc::new(AudioRingBuffer::new(1024));
        let running = Arc::new(AtomicBool::new(true));
        // Posición de escritura vista justo antes del último flush completado.
        let flush_floor = Arc::new(AtomicUsize::new(0));

        let rb_w = Arc::clone(&rb);
        let run_w = Arc::clone(&running);
        let writer = thread::spawn(move || {
            let mut next = 0usize;
            let mut chunk = [0.0f32; 128];
            while run_w.load(Ordering::Relaxed) && next + chunk.len() < MAX_SAMPLES {
                for (i, s) in chunk.iter_mut().enumerate() {
                    *s = (next + i + 1) as f32;
                }
                next += rb_w.push_samples(&chunk);
                assert!(
                    rb_w.available_samples() <= rb_w.capacity(),
                    "available_samples() supera la capacidad"
                );
            }
            next
        });

        let rb_r = Arc::clone(&rb);
        let run_r = Arc::clone(&running);
        let floor_r = Arc::clone(&flush_floor);
        let reader = thread::spawn(move || {
            let mut out = [0.0f32; 1024];
            let mut last = 0.0f32;
            let mut total = 0usize;
            while run_r.load(Ordering::Relaxed) {
                let floor = floor_r.load(Ordering::SeqCst);
                total += rb_r.pop_samples(&mut out);
                for &s in out.iter().filter(|&&s| s != 0.0) {
                    assert!(s > last, "secuencia no creciente: {s} tras {last}");
                    assert!(
                        (s as usize) > floor,
                        "audio anterior al flush reproducido: {s} <= {floor}"
                    );
                    last = s;
                }
            }
            total
        });

        let mut last_r = 0usize;
        for _ in 0..FLUSHES {
            let before = rb.read_pos.load(Ordering::Acquire);
            assert!(before >= last_r, "read_pos retrocedió: {before} < {last_r}");
            let w = rb.write_pos.load(Ordering::Acquire);
            rb.flush();
            flush_floor.store(w, Ordering::SeqCst);
            let after = rb.read_pos.load(Ordering::Acquire);
            assert!(after >= w, "flush() deshecho: read_pos {after} < {w}");
            last_r = after;
            std::hint::spin_loop();
        }

        running.store(false, Ordering::Relaxed);
        let written = writer.join().expect("writer thread failed");
        reader.join().expect("reader thread failed");
        assert!(written > 0);

        rb.flush();
        assert_eq!(rb.available_samples(), 0);
        assert!(rb.is_empty());
    }

    #[test]
    fn test_ring_buffer_flush_latency() {
        use std::time::Instant;

        let rb = AudioRingBuffer::new(DEFAULT_RING_BUFFER_CAPACITY);
        let chunk = vec![0.5f32; DEFAULT_RING_BUFFER_CAPACITY];

        // Measure flush latency over multiple cycles with full buffer
        let mut max_latency = std::time::Duration::ZERO;
        let mut total_latency = std::time::Duration::ZERO;
        let iterations = 50;

        for _ in 0..iterations {
            rb.push_samples(&chunk);
            assert_eq!(rb.available_samples(), DEFAULT_RING_BUFFER_CAPACITY);

            let t0 = Instant::now();
            rb.flush();
            let elapsed = t0.elapsed();

            assert_eq!(rb.available_samples(), 0);
            if elapsed > max_latency {
                max_latency = elapsed;
            }
            total_latency += elapsed;
        }

        let avg_latency = total_latency / (iterations as u32);

        // Gemini Live barge-in hard requirement: < 10 ms
        assert!(
            max_latency.as_millis() < 10,
            "max flush latency exceeded 10ms: {max_latency:?}"
        );
        // Lock-free ring buffer flush typically executes in < 100 microseconds
        assert!(
            avg_latency.as_micros() < 5000,
            "average flush latency too high: {avg_latency:?}"
        );
    }
}
