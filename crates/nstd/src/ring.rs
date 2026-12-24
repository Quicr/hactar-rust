//! A fixed size, statically allocatable byte ring buffer that a DMA engine can
//! fill or drain directly.
//!
//! The API mirrors `VecDeque<u8>` (`push_back`, `pop_front`, `len`, ...) and
//! adds "region" methods that expose the contiguous free or used part of the
//! storage so a DMA controller can be pointed straight at it.
//!
//! # Concurrency model
//!
//! This is a single-producer / single-consumer queue. All methods take `&self`
//! so the buffer can live in a `static` shared between main code and an
//! interrupt handler. The rules are:
//!
//! * producer side: [`push_back`](RingBuffer::push_back),
//!   [`push_slice`](RingBuffer::push_slice), [`free_region`](RingBuffer::free_region),
//!   [`commit`](RingBuffer::commit), [`commit_to_position`](RingBuffer::commit_to_position)
//! * consumer side: [`pop_front`](RingBuffer::pop_front), [`front`](RingBuffer::front),
//!   [`pop_slice`](RingBuffer::pop_slice), [`used_region`](RingBuffer::used_region),
//!   [`consume`](RingBuffer::consume), [`clear`](RingBuffer::clear)
//!
//! At most one context (main loop, one ISR, or one DMA channel) may use the
//! producer side at a time, and at most one the consumer side. The two sides
//! may run concurrently with each other. This is not checked; sharing a side
//! between contexts is a data race. Only plain loads and stores are used on the
//! indices (no read-modify-write), so it works on Cortex-M0 as well.
//!
//! # Using it with DMA
//!
//! Receive (peripheral to memory):
//! 1. `let (ptr, len) = RB.free_region();` and program the DMA with `ptr`/`len`.
//! 2. When it finishes, `RB.commit(bytes_transferred);`.
//!
//! Transmit (memory to peripheral):
//! 1. `let (ptr, len) = RB.used_region();` and program the DMA with `ptr`/`len`.
//! 2. When it finishes, `RB.consume(bytes_transferred);`.
//!
//! A region never wraps, so after a transfer that ends at the end of the
//! storage the next call returns the region at the start. A transfer may be
//! shorter than the data available; call again until `len` is 0.
//!
//! For circular-mode receive DMA, aim the DMA at the whole storage (see
//! [`as_mut_ptr`](RingBuffer::as_mut_ptr)) and periodically call
//! [`commit_to_position`](RingBuffer::commit_to_position) with the DMA write
//! offset (`N - NDTR` on STM32).
//!
//! The storage is plain `u8`, so there is no cache to maintain on the Cortex-M0
//! and M4 parts this workspace targets.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

pub struct RingBuffer<const N: usize> {
    buf: UnsafeCell<[u8; N]>,
    // Free running counters, only ever compared by wrapping subtraction. The
    // slot for a counter is `counter & (N - 1)`, which stays correct when the
    // counters wrap because N is a power of two.
    head: AtomicUsize, // next byte to read, written only by the consumer
    tail: AtomicUsize, // next byte to write, written only by the producer
}

// SAFETY: see the concurrency model in the module docs. The producer only
// writes slots that are not yet published through `tail`, and the consumer
// only reads slots that have been, with Release/Acquire ordering between them.
unsafe impl<const N: usize> Sync for RingBuffer<N> {}

impl<const N: usize> RingBuffer<N> {
    const MASK: usize = {
        assert!(
            N.is_power_of_two(),
            "RingBuffer size must be a power of two"
        );
        N - 1
    };

    /// Create an empty buffer. `const` so it can be placed in a `static`.
    pub const fn new() -> Self {
        // Force the power-of-two check to be evaluated at compile time.
        let _ = Self::MASK;
        RingBuffer {
            buf: UnsafeCell::new([0; N]),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn base(&self) -> *mut u8 {
        self.buf.get() as *mut u8
    }

    pub const fn capacity(&self) -> usize {
        N
    }

    /// Number of bytes currently stored.
    pub fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        tail.wrapping_sub(head)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_full(&self) -> bool {
        self.len() == N
    }

    /// Number of bytes that can still be pushed.
    pub fn free(&self) -> usize {
        N - self.len()
    }

    /// Pointer to the start of the whole storage, for circular-mode DMA. The
    /// buffer must not be used through the normal API for writing while a
    /// circular DMA owns the free space.
    pub fn as_mut_ptr(&self) -> *mut u8 {
        self.base()
    }

    // ---- producer side -------------------------------------------------

    /// Append a byte. If the buffer is full the byte is handed back.
    pub fn push_back(&self, value: u8) -> Result<(), u8> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) == N {
            return Err(value);
        }
        // SAFETY: the slot is free (not between head and tail) and in bounds.
        unsafe { self.base().add(tail & Self::MASK).write(value) };
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Append as much of `data` as fits and return how many bytes were taken.
    pub fn push_slice(&self, data: &[u8]) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = data.len().min(N - tail.wrapping_sub(head));
        let start = tail & Self::MASK;
        let first = n.min(N - start);
        // SAFETY: both ranges lie in free slots inside the storage.
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr(), self.base().add(start), first);
            core::ptr::copy_nonoverlapping(data.as_ptr().add(first), self.base(), n - first);
        }
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// The contiguous free space at the write position as `(pointer, length)`.
    /// Length is 0 when full. May be shorter than [`free`](Self::free) when the
    /// free space wraps around the end of the storage. Write into it (for
    /// example with DMA) and then call [`commit`](Self::commit).
    pub fn free_region(&self) -> (*mut u8, usize) {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let free = N - tail.wrapping_sub(head);
        let start = tail & Self::MASK;
        // SAFETY: start < N so the pointer is in bounds.
        (unsafe { self.base().add(start) }, free.min(N - start))
    }

    /// Publish `n` bytes written into [`free_region`](Self::free_region).
    /// `n` is clamped to the space available.
    pub fn commit(&self, n: usize) {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = n.min(N - tail.wrapping_sub(head));
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
    }

    /// For circular-mode receive DMA: publish everything the DMA has written
    /// up to storage offset `pos` (`N - NDTR`). Returns the number of bytes
    /// added. `pos == N` is treated as 0.
    ///
    /// This cannot tell "nothing new" from "a whole lap", so call it more
    /// often than the DMA can fill the buffer. The result is clamped to the
    /// free space, which means an overrun silently drops data rather than
    /// corrupting the queue.
    pub fn commit_to_position(&self, pos: usize) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        let n = (pos & Self::MASK).wrapping_sub(tail & Self::MASK) & Self::MASK;
        let n = n.min(N - tail.wrapping_sub(head));
        self.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    // ---- consumer side -------------------------------------------------

    /// Remove and return the oldest byte.
    pub fn pop_front(&self) -> Option<u8> {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        // SAFETY: the slot was published by the producer and is in bounds.
        let value = unsafe { self.base().add(head & Self::MASK).read() };
        self.head.store(head.wrapping_add(1), Ordering::Release);
        Some(value)
    }

    /// The oldest byte, without removing it.
    pub fn front(&self) -> Option<u8> {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        // SAFETY: as in `pop_front`.
        Some(unsafe { self.base().add(head & Self::MASK).read() })
    }

    /// Move up to `out.len()` bytes into `out`; returns how many were moved.
    pub fn pop_slice(&self, out: &mut [u8]) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let n = out.len().min(tail.wrapping_sub(head));
        let start = head & Self::MASK;
        let first = n.min(N - start);
        // SAFETY: both ranges lie in published slots inside the storage.
        unsafe {
            core::ptr::copy_nonoverlapping(self.base().add(start), out.as_mut_ptr(), first);
            core::ptr::copy_nonoverlapping(self.base(), out.as_mut_ptr().add(first), n - first);
        }
        self.head.store(head.wrapping_add(n), Ordering::Release);
        n
    }

    /// The contiguous stored data at the read position as `(pointer, length)`.
    /// Length is 0 when empty. May be shorter than [`len`](Self::len) when the
    /// data wraps around the end of the storage. Read from it (for example
    /// with DMA) and then call [`consume`](Self::consume).
    pub fn used_region(&self) -> (*const u8, usize) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let used = tail.wrapping_sub(head);
        let start = head & Self::MASK;
        // SAFETY: start < N so the pointer is in bounds.
        (unsafe { self.base().add(start) }, used.min(N - start))
    }

    /// Release `n` bytes read from [`used_region`](Self::used_region). `n` is
    /// clamped to the amount stored.
    pub fn consume(&self, n: usize) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let n = n.min(tail.wrapping_sub(head));
        self.head.store(head.wrapping_add(n), Ordering::Release);
    }

    /// Discard everything stored.
    pub fn clear(&self) {
        let tail = self.tail.load(Ordering::Acquire);
        self.head.store(tail, Ordering::Release);
    }
}

impl<const N: usize> Default for RingBuffer<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn push_pop_fifo() {
        let rb = RingBuffer::<4>::new();
        assert!(rb.is_empty());
        assert_eq!(rb.capacity(), 4);
        assert_eq!(rb.pop_front(), None);
        for b in 1..=4 {
            assert_eq!(rb.push_back(b), Ok(()));
        }
        assert!(rb.is_full());
        assert_eq!(rb.push_back(9), Err(9));
        assert_eq!(rb.front(), Some(1));
        for b in 1..=4 {
            assert_eq!(rb.pop_front(), Some(b));
        }
        assert!(rb.is_empty());
    }

    #[test]
    fn wraps_around_storage() {
        let rb = RingBuffer::<4>::new();
        for round in 0..20u8 {
            assert_eq!(rb.push_back(round), Ok(()));
            assert_eq!(rb.push_back(round.wrapping_add(100)), Ok(()));
            assert_eq!(rb.pop_front(), Some(round));
            assert_eq!(rb.pop_front(), Some(round.wrapping_add(100)));
        }
    }

    #[test]
    fn counters_wrap_past_usize_max() {
        let rb = RingBuffer::<8>::new();
        // Start both counters just below usize::MAX; 8 divides 2^k so the
        // slot index stays continuous across the wrap.
        let start = usize::MAX - 2;
        rb.head.store(start, Ordering::Relaxed);
        rb.tail.store(start, Ordering::Relaxed);
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(rb.push_slice(&data), 8);
        assert!(rb.is_full());
        assert_eq!(rb.len(), 8);
        let mut out = [0u8; 8];
        assert_eq!(rb.pop_slice(&mut out), 8);
        assert_eq!(out, data);
        assert!(rb.is_empty());
    }

    #[test]
    fn slice_ops_split_across_end() {
        let rb = RingBuffer::<8>::new();
        assert_eq!(rb.push_slice(&[0; 6]), 6);
        let mut tmp = [0u8; 6];
        assert_eq!(rb.pop_slice(&mut tmp), 6);
        // Write position is now 6, so this straddles the end.
        assert_eq!(rb.push_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9]), 8);
        assert_eq!(rb.push_slice(&[1]), 0);
        let mut out = [0u8; 10];
        assert_eq!(rb.pop_slice(&mut out), 8);
        assert_eq!(&out[..8], &[1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn dma_receive_regions() {
        let rb = RingBuffer::<8>::new();
        let (p, len) = rb.free_region();
        assert_eq!(len, 8);
        // Pretend DMA wrote 6 bytes.
        for i in 0..6 {
            unsafe { p.add(i).write(i as u8 + 10) };
        }
        rb.commit(6);
        assert_eq!(rb.len(), 6);
        assert_eq!(rb.pop_front(), Some(10));
        assert_eq!(rb.pop_front(), Some(11));
        assert_eq!(rb.pop_front(), Some(12));

        // 5 bytes are free but only 2 are contiguous before the end.
        let (_, len) = rb.free_region();
        assert_eq!(len, 2);
        rb.commit(2);
        // Now the free region has wrapped to the start.
        let (p2, len) = rb.free_region();
        assert_eq!(p2 as usize, rb.as_mut_ptr() as usize);
        assert_eq!(len, 3);
        rb.commit(100); // clamped
        assert!(rb.is_full());
        assert_eq!(rb.free_region().1, 0);
    }

    #[test]
    fn dma_transmit_regions() {
        let rb = RingBuffer::<8>::new();
        rb.push_slice(&[0; 6]);
        rb.consume(6);
        rb.push_slice(&[1, 2, 3, 4]); // 2 at the end, 2 at the start

        let (p, len) = rb.used_region();
        assert_eq!(len, 2);
        let first = unsafe { core::slice::from_raw_parts(p, len) };
        assert_eq!(first, &[1, 2]);
        rb.consume(len);

        let (p, len) = rb.used_region();
        assert_eq!(len, 2);
        let second = unsafe { core::slice::from_raw_parts(p, len) };
        assert_eq!(second, &[3, 4]);
        rb.consume(len);

        assert!(rb.is_empty());
        assert_eq!(rb.used_region().1, 0);
        rb.consume(5); // clamped, no underflow
        assert!(rb.is_empty());
    }

    #[test]
    fn circular_dma_commit_to_position() {
        let rb = RingBuffer::<8>::new();
        let base = rb.as_mut_ptr();
        // DMA wrote 5 bytes.
        for i in 0..5 {
            unsafe { base.add(i).write(i as u8 + 1) };
        }
        assert_eq!(rb.commit_to_position(5), 5);
        assert_eq!(rb.commit_to_position(5), 0);
        let mut out = [0u8; 5];
        assert_eq!(rb.pop_slice(&mut out), 5);
        assert_eq!(out, [1, 2, 3, 4, 5]);

        // DMA wrapped: wrote slots 5,6,7,0,1 so the position is now 2.
        for (i, v) in [5usize, 6, 7, 0, 1].iter().zip(20u8..) {
            unsafe { base.add(*i).write(v) };
        }
        assert_eq!(rb.commit_to_position(2), 5);
        let mut out = [0u8; 5];
        assert_eq!(rb.pop_slice(&mut out), 5);
        assert_eq!(out, [20, 21, 22, 23, 24]);

        // Position N is the same as 0.
        assert_eq!(rb.commit_to_position(8), 6);
    }

    #[test]
    fn clear_empties() {
        let rb = RingBuffer::<4>::new();
        rb.push_slice(&[1, 2, 3]);
        rb.clear();
        assert!(rb.is_empty());
        assert_eq!(rb.pop_front(), None);
    }

    #[test]
    fn const_new_in_static() {
        static RB: RingBuffer<16> = RingBuffer::new();
        assert_eq!(RB.push_back(5), Ok(()));
        assert_eq!(RB.pop_front(), Some(5));
    }

    #[test]
    fn producer_and_consumer_threads() {
        use std::sync::Arc;
        let rb = Arc::new(RingBuffer::<16>::new());
        let p = rb.clone();
        let producer = std::thread::spawn(move || {
            for i in 0..10_000u32 {
                while p.push_back(i as u8).is_err() {
                    std::thread::yield_now();
                }
            }
        });
        for i in 0..10_000u32 {
            loop {
                if let Some(b) = rb.pop_front() {
                    assert_eq!(b, i as u8);
                    break;
                }
                std::thread::yield_now();
            }
        }
        producer.join().unwrap();
    }
}
