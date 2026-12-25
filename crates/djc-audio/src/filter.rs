//! The filter for the effects dial and for automation in a mix.

/// Topology-preserving state-variable filter, which stays stable while the cutoff moves.
#[derive(Clone, Copy)]
pub(crate) struct Svf {
    ic1: [f32; 2],
    ic2: [f32; 2],
}

/// Below this amount the filter is off.
const REST: f32 = 0.02;

impl Svf {
    pub const fn new() -> Self {
        Self { ic1: [0.0; 2], ic2: [0.0; 2] }
    }

    /// Lowpass for `amount` below 0, highpass above, up to -1 and 1.
    #[inline]
    pub fn sweep(&mut self, x: [f32; 2], amount: f32, rate: f32) -> [f32; 2] {
        if amount.abs() <= REST {
            return x;
        }
        let k = (amount.abs() - REST) / (1.0 - REST);
        // Exponential: 18 kHz down to 150 Hz, or 30 Hz up to 5 kHz.
        let hz =
            if amount < 0.0 { 18_000.0 * (150.0f32 / 18_000.0).powf(k) } else { 30.0 * (5_000.0f32 / 30.0).powf(k) };
        self.run(x, (std::f32::consts::PI * (hz / rate).min(0.45)).tan(), amount > 0.0)
    }

    #[inline]
    pub fn low(&mut self, x: [f32; 2], hz: f32, rate: f32) -> [f32; 2] {
        self.run(x, (std::f32::consts::PI * (hz / rate).min(0.45)).tan(), false)
    }

    #[inline]
    pub fn high(&mut self, x: [f32; 2], hz: f32, rate: f32) -> [f32; 2] {
        self.run(x, (std::f32::consts::PI * (hz / rate).min(0.45)).tan(), true)
    }

    /// Narrow bandpass.
    #[inline]
    pub fn band(&mut self, x: [f32; 2], hz: f32, rate: f32) -> [f32; 2] {
        const K: f32 = 0.22;
        let g = (std::f32::consts::PI * (hz / rate).min(0.45)).tan();
        let a1 = 1.0 / (1.0 + g * (g + K));
        std::array::from_fn(|c| {
            let v3 = x[c] - self.ic2[c];
            let v1 = a1 * (self.ic1[c] + g * v3);
            let v2 = self.ic2[c] + g * v1;
            self.ic1[c] = 2.0 * v1 - self.ic1[c];
            self.ic2[c] = 2.0 * v2 - self.ic2[c];
            v1 * K
        })
    }

    #[inline]
    fn run(&mut self, x: [f32; 2], g: f32, high: bool) -> [f32; 2] {
        const K: f32 = 0.9;
        let a1 = 1.0 / (1.0 + g * (g + K));
        std::array::from_fn(|c| {
            let v3 = x[c] - self.ic2[c];
            let v1 = a1 * (self.ic1[c] + g * v3);
            let v2 = self.ic2[c] + g * v1;
            self.ic1[c] = 2.0 * v1 - self.ic1[c];
            self.ic2[c] = 2.0 * v2 - self.ic2[c];
            if high { x[c] - K * v1 - v2 } else { v2 }
        })
    }
}
