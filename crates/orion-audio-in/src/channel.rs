//! Non-blocking bounded async/sync channel with drop-oldest policy on backpressure.
//!
//! Designed specifically so the audio callback thread NEVER blocks,
//! while preserving the freshest audio chunks and waveform bars for UI and WebSocket uplink.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use tokio::sync::Notify;

/// Audio chunk tuple:
/// - `0`: 16000 Hz PCM signed 16-bit little-endian mono bytes (e.g. 640 bytes for 20ms frame),
///   or empty if suppressed by PTT released / Mute.
/// - `1`: Real-time normalized waveform visualization bars in `[0.0, 1.0]`.
pub type AudioChunk = (Vec<u8>, Vec<f32>);

/// Error returned when attempting non-blocking receive from `AudioInReceiver`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TryRecvError {
    /// Channel is currently empty.
    Empty,
    /// Channel has been closed and has no more items.
    Closed,
}

impl core::fmt::Display for TryRecvError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Empty => write!(f, "channel is empty"),
            Self::Closed => write!(f, "channel is closed"),
        }
    }
}

impl std::error::Error for TryRecvError {}

struct SharedQueue {
    queue: Mutex<VecDeque<AudioChunk>>,
    notify: Notify,
    capacity: usize,
    closed: AtomicBool,
    dropped_count: AtomicU64,
    /// Live `AudioInSender`s; the last one to drop closes the channel.
    senders: AtomicUsize,
}

impl SharedQueue {
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
}

/// Sender handle for audio frames. Never blocks on audio callback threads.
pub struct AudioInSender {
    shared: Arc<SharedQueue>,
}

impl Clone for AudioInSender {
    fn clone(&self) -> Self {
        self.shared.senders.fetch_add(1, Ordering::Relaxed);
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl std::fmt::Debug for AudioInSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioInSender")
            .field("capacity", &self.shared.capacity)
            .field("closed", &self.is_closed())
            .finish()
    }
}

impl AudioInSender {
    /// Sends an audio chunk. If the bounded channel is full, drops the oldest chunk
    /// to avoid backpressure latency and never blocks the sender.
    ///
    /// Never waits for the lock either: `std::sync::Mutex` (SRWLock on Windows) does
    /// block while the consumer holds it, so if it is busy this chunk is dropped and
    /// counted in [`Self::dropped_chunks`] instead of stalling the audio callback.
    ///
    /// Returns `true` if accepted (delivered or dropped by backpressure), or `false`
    /// if the channel was closed.
    pub fn send(&self, chunk: AudioChunk) -> bool {
        if self.shared.closed.load(Ordering::Relaxed) {
            return false;
        }

        let mut queue = match self.shared.queue.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.shared.dropped_count.fetch_add(1, Ordering::Relaxed);
                return true;
            }
        };

        if self.shared.closed.load(Ordering::Relaxed) {
            return false;
        }

        // Drop oldest chunk when capacity reached
        if queue.len() >= self.shared.capacity {
            queue.pop_front();
            self.shared.dropped_count.fetch_add(1, Ordering::Relaxed);
        }

        queue.push_back(chunk);
        drop(queue);

        // Notify waiting async receiver
        self.shared.notify.notify_one();
        true
    }

    /// Closes the channel.
    pub fn close(&self) {
        self.shared.close();
    }

    /// Returns whether the channel is closed.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Relaxed)
    }

    /// Returns the capacity of the channel.
    pub fn capacity(&self) -> usize {
        self.shared.capacity
    }

    /// Returns the total number of audio chunks dropped due to queue backpressure.
    pub fn dropped_chunks(&self) -> u64 {
        self.shared.dropped_count.load(Ordering::Relaxed)
    }

    /// Resets the dropped chunks counter to zero, returning the previous count.
    pub fn reset_dropped_chunks(&self) -> u64 {
        self.shared.dropped_count.swap(0, Ordering::Relaxed)
    }
}

/// Receiver handle for audio frames. Supports both async awaiting and non-blocking polling.
pub struct AudioInReceiver {
    shared: Arc<SharedQueue>,
}

impl std::fmt::Debug for AudioInReceiver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioInReceiver")
            .field("capacity", &self.shared.capacity)
            .field("closed", &self.is_closed())
            .finish()
    }
}

impl AudioInReceiver {
    /// Asynchronously receives the next audio chunk.
    ///
    /// Returns `None` when the channel is closed and all buffered items have been consumed.
    pub async fn recv(&mut self) -> Option<AudioChunk> {
        let shared = Arc::clone(&self.shared);
        loop {
            // Register interest BEFORE checking state: `close()` uses `notify_waiters`,
            // which leaves no permit, so a close landing between the checks and the wait
            // would otherwise be lost and `recv` would hang forever.
            let notified = shared.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            if let Ok(item) = self.try_recv() {
                return Some(item);
            }

            if self.is_closed() {
                // Double check queue in case it closed just before try_recv
                return self.try_recv().ok();
            }

            notified.await;
        }
    }

    /// Attempts to synchronously receive an audio chunk without blocking.
    pub fn try_recv(&mut self) -> Result<AudioChunk, TryRecvError> {
        let mut queue = match self.shared.queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        if let Some(item) = queue.pop_front() {
            Ok(item)
        } else if self.shared.closed.load(Ordering::Relaxed) {
            Err(TryRecvError::Closed)
        } else {
            Err(TryRecvError::Empty)
        }
    }

    /// Returns the number of items currently buffered in the queue.
    pub fn len(&self) -> usize {
        let queue = match self.shared.queue.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        queue.len()
    }

    /// Returns `true` if the queue is currently empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Closes the channel.
    pub fn close(&self) {
        self.shared.close();
    }

    /// Returns whether the channel is closed.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Relaxed)
    }

    /// Returns the total number of audio chunks dropped due to queue backpressure.
    pub fn dropped_chunks(&self) -> u64 {
        self.shared.dropped_count.load(Ordering::Relaxed)
    }

    /// Resets the dropped chunks counter to zero, returning the previous count.
    pub fn reset_dropped_chunks(&self) -> u64 {
        self.shared.dropped_count.swap(0, Ordering::Relaxed)
    }
}

impl Drop for AudioInSender {
    fn drop(&mut self) {
        // Explicit counter: `Arc::strong_count` raced when two clones dropped at once.
        if self.shared.senders.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.shared.close();
        }
    }
}

impl Drop for AudioInReceiver {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
    }
}

/// Creates a new bounded audio channel with the given capacity.
///
/// Default recommended capacity is 64 chunks (~1.28 seconds of audio at 20ms frames).
pub fn audio_channel(capacity: usize) -> (AudioInSender, AudioInReceiver) {
    let cap = capacity.max(1);
    let shared = Arc::new(SharedQueue {
        queue: Mutex::new(VecDeque::with_capacity(cap)),
        notify: Notify::new(),
        capacity: cap,
        closed: AtomicBool::new(false),
        dropped_count: AtomicU64::new(0),
        senders: AtomicUsize::new(1),
    });

    (
        AudioInSender {
            shared: shared.clone(),
        },
        AudioInReceiver { shared },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Q2-13: `send` se llama desde el callback de cpal y no puede esperar a que el
    /// consumidor suelte el lock: si está ocupado, descarta el chunk y lo cuenta.
    #[test]
    fn test_send_never_blocks_while_consumer_holds_lock() {
        let (tx, rx) = audio_channel(4);
        let guard = rx.shared.queue.lock().unwrap();

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let sender = tx.clone();
        let t = std::thread::spawn(move || {
            let delivered = sender.send((vec![1u8; 4], vec![0.5]));
            let _ = done_tx.send(delivered);
        });

        let res = done_rx.recv_timeout(Duration::from_secs(2));
        drop(guard); // libera siempre, para no colgar el test en RED
        t.join().unwrap();
        assert_eq!(res, Ok(true), "send bloqueó el hilo de audio");
        assert_eq!(tx.dropped_chunks(), 1);
    }

    /// Q2-14: dos clones soltados a la vez deben cerrar el canal (antes, con
    /// `Arc::strong_count`, ambos podían ver 3 y ninguno cerraba).
    #[test]
    fn test_concurrent_sender_drops_close_channel() {
        for _ in 0..2000 {
            let (tx, rx) = audio_channel(4);
            let tx2 = tx.clone();
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let b2 = Arc::clone(&barrier);
            let t = std::thread::spawn(move || {
                b2.wait();
                drop(tx2);
            });
            barrier.wait();
            drop(tx);
            t.join().unwrap();
            assert!(rx.is_closed(), "ningún sender cerró el canal");
        }
    }

    /// Q2-14: `recv()` no puede perder la señal de cierre aunque llegue justo entre la
    /// comprobación y la espera.
    #[test]
    fn test_recv_never_misses_close() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            for _ in 0..2000 {
                let (tx, mut rx) = audio_channel(4);
                let waiter = tokio::spawn(async move { rx.recv().await });
                tokio::task::yield_now().await;
                tx.close();
                let res = tokio::time::timeout(Duration::from_secs(2), waiter).await;
                assert!(matches!(res, Ok(Ok(None))), "recv() se colgó tras close()");
            }
        });
    }
}
