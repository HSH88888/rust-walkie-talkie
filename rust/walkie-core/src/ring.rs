// SPDX-License-Identifier: MIT
//! Lock-free single-producer / single-consumer ring of `i16` PCM samples,
//! shared between the AAudio callback thread and the network thread.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct SampleRing {
    buf: UnsafeCell<Vec<i16>>,
    cap: usize,
    mask: usize,
    w: AtomicUsize,
    r: AtomicUsize,
}

// Safety: one writer (audio input / network thread) and one reader (the other
// side) touch disjoint slots; indices are published with Release/Acquire.
unsafe impl Sync for SampleRing {}
unsafe impl Send for SampleRing {}

impl SampleRing {
    /// `min_capacity` is rounded up to a power of two.
    pub fn new(min_capacity: usize) -> SampleRing {
        let mut cap = 256;
        while cap < min_capacity {
            cap <<= 1;
        }
        SampleRing {
            buf: UnsafeCell::new(vec![0i16; cap]),
            cap,
            mask: cap - 1,
            w: AtomicUsize::new(0),
            r: AtomicUsize::new(0),
        }
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn available(&self) -> usize {
        let w = self.w.load(Ordering::Acquire);
        let r = self.r.load(Ordering::Acquire);
        w.wrapping_sub(r)
    }

    /// Append samples, dropping the oldest when the ring would overflow.
    pub fn push(&self, samples: &[i16]) {
        let w = self.w.load(Ordering::Relaxed);
        let mut r = self.r.load(Ordering::Relaxed);
        for (i, &s) in samples.iter().enumerate() {
            let idx = (w + i) & self.mask;
            unsafe {
                (&mut *self.buf.get())[idx] = s;
            }
        }
        let nw = w + samples.len();
        self.w.store(nw, Ordering::Release);
        if nw.wrapping_sub(r) > self.cap {
            r = nw - self.cap;
            self.r.store(r, Ordering::Release);
        }
    }

    /// Read up to `out.len()` samples.  Returns how many were real samples;
    /// the rest of `out` is zero filled (silence).
    pub fn pop(&self, out: &mut [i16]) -> usize {
        let r = self.r.load(Ordering::Relaxed);
        let w = self.w.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r).min(out.len());
        for i in 0..avail {
            out[i] = unsafe { (&*self.buf.get())[(r + i) & self.mask] };
        }
        for s in out[avail..].iter_mut() {
            *s = 0;
        }
        self.r.store(r + avail, Ordering::Release);
        avail
    }

    /// Throw away all but the newest `keep` samples (latency catch-up).
    pub fn skip_to_latest(&self, keep: usize) {
        let w = self.w.load(Ordering::Acquire);
        let r = self.r.load(Ordering::Relaxed);
        if w.wrapping_sub(r) > keep {
            self.r.store(w - keep, Ordering::Release);
        }
    }

    pub fn clear(&self) {
        let w = self.w.load(Ordering::Acquire);
        self.r.store(w, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_push_pop() {
        let ring = SampleRing::new(1024);
        let data: Vec<i16> = (0..300).collect();
        ring.push(&data);
        assert_eq!(ring.available(), 300);
        let mut out = vec![0i16; 400];
        let n = ring.pop(&mut out);
        assert_eq!(n, 300);
        assert_eq!(&out[..300], &data[..]);
        assert_eq!(out[300], 0);
        assert_eq!(ring.available(), 0);
    }

    #[test]
    fn overflow_drops_oldest() {
        let ring = SampleRing::new(256);
        let data: Vec<i16> = (0..1000).collect();
        ring.push(&data);
        assert_eq!(ring.available(), 256);
        let mut out = vec![0i16; 256];
        assert_eq!(ring.pop(&mut out), 256);
        // newest 256 samples survive
        assert_eq!(out[0], 744);
        assert_eq!(out[255], 999);
    }

    #[test]
    fn skip_to_latest_keeps_tail() {
        let ring = SampleRing::new(1024);
        let data: Vec<i16> = (0..800).collect();
        ring.push(&data);
        ring.skip_to_latest(100);
        assert_eq!(ring.available(), 100);
        let mut out = vec![0i16; 100];
        ring.pop(&mut out);
        assert_eq!(out[0], 700);
        assert_eq!(out[99], 799);
    }

    #[test]
    fn threads_stay_consistent() {
        use std::sync::Arc;
        let ring = Arc::new(SampleRing::new(512));
        let r2 = ring.clone();
        let writer = std::thread::spawn(move || {
            for i in 0..50_000i32 {
                r2.push(&[(i % 1000) as i16]);
            }
        });
        let mut got = 0usize;
        while got < 40_000 {
            let mut out = vec![0i16; 64];
            got += ring.pop(&mut out);
        }
        writer.join().unwrap();
        assert!(got >= 40_000);
    }
}
