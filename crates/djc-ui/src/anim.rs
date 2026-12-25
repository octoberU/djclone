//! Easing curves (from the `keyframe` crate), timelines and springs.

use keyframe::{EasingFunction, functions as f};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ease {
    Linear,
    InQuad,
    OutQuad,
    InCubic,
    #[default]
    OutCubic,
    InOutCubic,
    OutQuint,
    InOutQuint,
    OutBack,
    OutElastic,
}

impl Ease {
    pub fn at(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0) as f64;
        (match self {
            Ease::Linear => x,
            Ease::InQuad => f::EaseInQuad.y(x),
            Ease::OutQuad => f::EaseOutQuad.y(x),
            Ease::InCubic => f::EaseInCubic.y(x),
            Ease::OutCubic => f::EaseOutCubic.y(x),
            Ease::InOutCubic => f::EaseInOutCubic.y(x),
            Ease::OutQuint => f::EaseOutQuint.y(x),
            Ease::InOutQuint => f::EaseInOutQuint.y(x),
            Ease::OutBack => 1.0 + 2.70158 * (x - 1.0).powi(3) + 1.70158 * (x - 1.0).powi(2),
            Ease::OutElastic if x <= 0.0 || x >= 1.0 => x,
            Ease::OutElastic => 1.0 + 2f64.powf(-10.0 * x) * ((x * 10.0 - 0.75) * std::f64::consts::TAU / 3.0).sin(),
        }) as f32
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Time since something appeared. All entrance motion is computed from it, so animations need no state of their own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timeline {
    pub t: f32,
}

impl Timeline {
    pub fn tick(&mut self, dt: f32) {
        self.t += dt;
    }
    pub fn restart(&mut self) {
        self.t = 0.0;
    }
    /// 0 before `delay`, 1 after `delay + duration`, eased in between.
    pub fn ease(&self, delay: f32, duration: f32, curve: Ease) -> f32 {
        curve.at((self.t - delay) / duration.max(1e-4))
    }
    /// [`Self::ease`] for item `i` of a list, each starting `step` later.
    pub fn stagger(&self, i: usize, delay: f32, step: f32, duration: f32, curve: Ease) -> f32 {
        self.ease(delay + i as f32 * step, duration, curve)
    }
    /// 1 at `delay`, decaying to 0.
    pub fn pulse(&self, delay: f32, duration: f32) -> f32 {
        if self.t < delay { 0.0 } else { 1.0 - self.ease(delay, duration, Ease::OutCubic) }
    }
}

/// Damped spring. The target can change at any time without a jump.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    /// Oscillations per second.
    pub frequency: f32,
    /// 1 is critically damped, lower values bounce.
    pub damping: f32,
}

impl Spring {
    pub fn new(value: f32, frequency: f32, damping: f32) -> Self {
        Self { value, velocity: 0.0, target: value, frequency, damping }
    }
    pub fn snap(&mut self, value: f32) {
        (self.value, self.target, self.velocity) = (value, value, 0.0);
    }
    /// Implicit integration, so it stays stable on long frames.
    pub fn tick(&mut self, dt: f32) -> f32 {
        let w = self.frequency * std::f32::consts::TAU;
        let (k, c) = (w * w, 2.0 * self.damping * w);
        let steps = (dt / 0.004).ceil().clamp(1.0, 64.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            self.velocity = (self.velocity + h * k * (self.target - self.value)) / (1.0 + h * c + h * h * k);
            self.value += h * self.velocity;
        }
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        use Ease::*;
        for e in [Linear, InQuad, OutQuad, InCubic, OutCubic, InOutCubic, OutQuint, InOutQuint, OutBack, OutElastic] {
            assert!(e.at(-1.0).abs() < 1e-5 && (e.at(2.0) - 1.0).abs() < 1e-5, "{e:?}");
        }
        assert!((0..100).any(|i| OutBack.at(i as f32 / 100.0) > 1.02));
    }

    #[test]
    fn springs_settle_even_on_huge_frames() {
        for dt in [0.001, 0.016, 0.5, 5.0] {
            let mut s = Spring::new(0.0, 4.0, 0.5);
            s.target = 10.0;
            (0..(8.0 / dt) as u32 + 4).for_each(|_| _ = s.tick(dt));
            assert!((s.value - 10.0).abs() < 0.05, "dt {dt}: {}", s.value);
        }
    }
}
