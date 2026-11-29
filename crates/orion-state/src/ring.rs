use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// A bounded FIFO ring buffer that evicts the oldest element when capacity is reached.
///
/// Deserialization goes through [`RingRepr`] so the capacity invariant (`>= 1`,
/// `len <= capacity`) also holds for data coming from JSON (Q1-17).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "RingRepr<T>")]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct BoundedRingBuffer<T> {
    items: VecDeque<T>,
    capacity: usize,
}

/// Wire shape of [`BoundedRingBuffer`]; converted with the invariants re-applied.
#[derive(Deserialize)]
struct RingRepr<T> {
    items: VecDeque<T>,
    capacity: usize,
}

impl<T> From<RingRepr<T>> for BoundedRingBuffer<T> {
    fn from(repr: RingRepr<T>) -> Self {
        let mut ring = Self {
            items: repr.items,
            capacity: repr.capacity,
        };
        // Clamps capacity to >= 1 and evicts the oldest overflow.
        ring.set_capacity(repr.capacity);
        ring
    }
}

impl<T> BoundedRingBuffer<T> {
    /// Creates a new bounded ring buffer with the specified maximum capacity.
    /// If capacity is 0, capacity is automatically clamped to 1.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            items: VecDeque::with_capacity(cap),
            capacity: cap,
        }
    }

    /// Maximum capacity of the ring buffer.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Number of elements currently in the buffer.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// True if the buffer contains no elements.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// True if the buffer has reached maximum capacity.
    pub fn is_full(&self) -> bool {
        self.items.len() >= self.capacity
    }

    /// Pushes an item into the buffer.
    /// If the buffer is full, the oldest item is evicted and returned as `Some(evicted)`.
    pub fn push(&mut self, item: T) -> Option<T> {
        let evicted = if self.items.len() >= self.capacity {
            self.items.pop_front()
        } else {
            None
        };
        self.items.push_back(item);
        evicted
    }

    /// Clears all elements from the buffer.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Access the oldest element in the buffer.
    pub fn oldest(&self) -> Option<&T> {
        self.items.front()
    }

    /// Access the newest element in the buffer.
    pub fn newest(&self) -> Option<&T> {
        self.items.back()
    }

    /// Access an element by zero-based index from oldest (0) to newest (len - 1).
    pub fn get(&self, index: usize) -> Option<&T> {
        self.items.get(index)
    }

    /// Replaces the element at `index` (oldest = 0). Returns the previous value,
    /// or gives `item` back as `Err` if the index is out of bounds.
    pub fn replace_at(&mut self, index: usize, item: T) -> Result<T, T> {
        match self.items.get_mut(index) {
            Some(slot) => Ok(std::mem::replace(slot, item)),
            None => Err(item),
        }
    }

    /// Iterator over elements from oldest to newest.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    /// Iterator over elements from newest to oldest.
    pub fn iter_rev(&self) -> impl Iterator<Item = &T> {
        self.items.iter().rev()
    }

    /// Converts the buffer elements to a contiguous `Vec<T>` in chronological order (oldest to newest).
    pub fn to_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.items.iter().cloned().collect()
    }

    /// Converts the buffer elements to a contiguous `Vec<T>` in reverse chronological order (newest to oldest).
    pub fn to_vec_newest_first(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.items.iter().rev().cloned().collect()
    }

    /// Dynamically adjusts the capacity of the ring buffer.
    /// Capacity is clamped to at least 1. If the current number of elements
    /// exceeds the new capacity, oldest elements are evicted until `len() <= capacity`.
    pub fn set_capacity(&mut self, capacity: usize) {
        let cap = capacity.max(1);
        self.capacity = cap;
        while self.items.len() > self.capacity {
            self.items.pop_front();
        }
    }

    /// Checks if the buffer contains the specified element.
    pub fn contains(&self, item: &T) -> bool
    where
        T: PartialEq,
    {
        self.items.contains(item)
    }

    /// Retains only the elements specified by the predicate.
    pub fn retain<F>(&mut self, f: F)
    where
        F: FnMut(&T) -> bool,
    {
        self.items.retain(f);
    }
}

impl<T> Default for BoundedRingBuffer<T> {
    fn default() -> Self {
        Self::new(60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_eviction_cap() {
        let mut ring = BoundedRingBuffer::new(3);
        assert_eq!(ring.capacity(), 3);
        assert_eq!(ring.len(), 0);
        assert!(ring.is_empty());

        assert_eq!(ring.push(1), None);
        assert_eq!(ring.push(2), None);
        assert_eq!(ring.push(3), None);
        assert!(ring.is_full());
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.to_vec(), vec![1, 2, 3]);

        // Evict oldest (1)
        let evicted = ring.push(4);
        assert_eq!(evicted, Some(1));
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.to_vec(), vec![2, 3, 4]);
        assert_eq!(ring.oldest(), Some(&2));
        assert_eq!(ring.newest(), Some(&4));

        // Evict 2
        assert_eq!(ring.push(5), Some(2));
        assert_eq!(ring.to_vec(), vec![3, 4, 5]);
        assert_eq!(ring.to_vec_newest_first(), vec![5, 4, 3]);
    }

    #[test]
    fn test_ring_buffer_zero_capacity_clamped() {
        let mut ring = BoundedRingBuffer::new(0);
        assert_eq!(ring.capacity(), 1);
        ring.push(10);
        assert_eq!(ring.push(20), Some(10));
        assert_eq!(ring.len(), 1);
        assert_eq!(ring.newest(), Some(&20));
    }

    #[test]
    fn test_ring_buffer_resize_capacity() {
        let mut ring = BoundedRingBuffer::new(5);
        for i in 1..=5 {
            ring.push(i);
        }
        assert_eq!(ring.to_vec(), vec![1, 2, 3, 4, 5]);

        // Shrink capacity to 3 -> evicts 1 and 2
        ring.set_capacity(3);
        assert_eq!(ring.capacity(), 3);
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.to_vec(), vec![3, 4, 5]);

        // Shrink to 0 -> clamped to 1 -> evicts 3 and 4
        ring.set_capacity(0);
        assert_eq!(ring.capacity(), 1);
        assert_eq!(ring.len(), 1);
        assert_eq!(ring.to_vec(), vec![5]);

        // Expand capacity to 4
        ring.set_capacity(4);
        assert_eq!(ring.capacity(), 4);
        ring.push(6);
        ring.push(7);
        assert_eq!(ring.to_vec(), vec![5, 6, 7]);
    }

    #[test]
    fn test_ring_buffer_contains_and_retain() {
        let mut ring = BoundedRingBuffer::new(10);
        ring.push(10);
        ring.push(20);
        ring.push(30);

        assert!(ring.contains(&20));
        assert!(!ring.contains(&40));

        ring.retain(|&x| x != 20);
        assert_eq!(ring.to_vec(), vec![10, 30]);
        assert_eq!(ring.len(), 2);
    }
}
