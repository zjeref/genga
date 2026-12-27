//! Second order filters (Robert Bristow-Johnson's cookbook formulas).

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    s: [f32; 2],
}
impl Biquad {
    fn new(b: [f32; 3], a: [f32; 3]) -> Biquad {
        Biquad { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], s: [0.0; 2] }
    }
    /// cos w, alpha
    fn at(rate: f32, f: f32, q: f32) -> (f32, f32) {
        let w = TAU * (f / rate).clamp(1e-5, 0.49);
        (w.cos(), w.sin() / (2.0 * q.max(0.05)))
    }
    pub fn low(rate: f32, f: f32, q: f32) -> Biquad {
        let (c, al) = Self::at(rate, f, q);
        Self::new([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    pub fn high(rate: f32, f: f32, q: f32) -> Biquad {
        let (c, al) = Self::at(rate, f, q);
        Self::new([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    /// 1 at the middle
    pub fn band(rate: f32, f: f32, q: f32) -> Biquad {
        let (c, al) = Self::at(rate, f, q);
        Self::new([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al])
    }
    /// Changes the frequency while running, without a click.
    pub fn tune(&mut self, to: Biquad) {
        (self.a, self.b) = (to.a, to.b);
    }
    pub fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
