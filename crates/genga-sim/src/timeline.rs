//! The frames a solver has computed.

use std::{collections::BTreeMap, sync::Arc};

/// States of whole frames, counted from the start of the simulation. When they need more memory than
/// `budget`, every other one is dropped (then three of four, and so on); a dropped frame is computed
/// again from the nearest one before it, which gives the same numbers.
pub(crate) struct Timeline<S> {
    frames: BTreeMap<i32, Arc<S>>,
    /// where the simulation stands: always kept, so that playing forward costs one step per frame
    last: Option<(i32, Arc<S>)>,
    stride: i32,
    bytes: usize,
    pub budget: usize,
}
impl<S> Default for Timeline<S> {
    fn default() -> Self {
        Timeline { frames: BTreeMap::new(), last: None, stride: 1, bytes: 0, budget: 512 << 20 }
    }
}
impl<S> Timeline<S> {
    pub fn get(&self, k: i32) -> Option<Arc<S>> {
        self.last.as_ref().filter(|l| l.0 == k).map(|l| l.1.clone()).or_else(|| self.frames.get(&k).cloned())
    }
    /// The latest known frame at or before `k`.
    pub fn before(&self, k: i32) -> Option<(i32, Arc<S>)> {
        let a = self.frames.range(..=k).next_back().map(|(k, s)| (*k, s.clone()));
        let b = self.last.clone().filter(|l| l.0 <= k);
        match (a, b) {
            (Some(a), Some(b)) => Some(if b.0 >= a.0 { b } else { a }),
            (a, b) => a.or(b),
        }
    }
    /// Returns true when memory ran short for the first time.
    pub fn put(&mut self, k: i32, s: S, bytes: usize) -> bool {
        let s = Arc::new(s);
        self.last = Some((k, s.clone()));
        if k % self.stride == 0 && self.frames.insert(k, s).is_none() {
            self.bytes += bytes;
        }
        let first = self.stride == 1;
        let mut thinned = false;
        while self.bytes > self.budget && self.frames.len() > 2 {
            self.stride *= 2;
            let (n, stride) = (self.frames.len(), self.stride);
            self.frames.retain(|k, _| k % stride == 0);
            self.bytes = self.bytes / n * self.frames.len();
            thinned = true;
        }
        first && thinned
    }
    /// Number of the last frame reached.
    pub fn reached(&self) -> Option<i32> {
        self.last.as_ref().map(|l| l.0).max(self.frames.keys().next_back().copied())
    }
}

/// Where a frame lies: whole frames since the start and the fraction after it.
pub(crate) fn split(frame: f32, start: f32) -> (i32, f32) {
    let x = frame - start;
    let k = (x + 1e-3).floor();
    let t = x - k;
    (k as i32, if t < 1e-3 { 0.0 } else { t })
}

/// Collects each warning once and passes it to the log.
#[derive(Default)]
pub(crate) struct Warnings(Vec<String>);
impl Warnings {
    pub fn add(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.0.contains(&w) {
            log::warn!("{w}");
            self.0.push(w);
        }
    }
    pub fn list(&self) -> &[String] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thins_out_and_finds_the_nearest() {
        let mut t = Timeline { budget: 1000, ..Default::default() };
        let mut told = 0;
        for k in 0..100 {
            told += t.put(k, k, 100) as i32;
        }
        assert_eq!(told, 1);
        assert!(t.frames.len() <= 10 && t.bytes <= 1000, "{}", t.frames.len());
        assert_eq!((*t.get(0).unwrap(), *t.get(99).unwrap()), (0, 99));
        let (k, s) = t.before(77).unwrap();
        assert!(k == *s && k <= 77 && k > 77 - t.stride);
        assert_eq!(split(12.5, 1.0), (11, 0.5));
        assert_eq!(split(12.0, 1.0), (11, 0.0));
        assert_eq!(split(0.25, 1.0).0, -1);
    }
}
