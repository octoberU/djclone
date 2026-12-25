//! How loud every note is over time (a constant-Q transform).

use super::RATE;
use std::f64::consts::{LN_2, TAU};

/// Two per semitone, six octaves up from an E.
pub const NOTES: usize = 144;
const PER_OCTAVE: f64 = 24.0;
const LOWEST: f64 = 41.2;
const HOP: usize = 4096;
const LANES: usize = 16;

/// A windowed wave of one note, long enough to tell it from its neighbours.
struct Wave {
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Wave {
    fn new(note: usize) -> Self {
        let pitch = LOWEST * (note as f64 / PER_OCTAVE).exp2();
        let step = (2.0 * LN_2 / PER_OCTAVE).exp();
        let length = (step + 1.0) / (step - 1.0) * RATE as f64 / pitch;
        let (before, after) = ((length / 2.0).ceil(), (length / 2.0).floor());
        let size = before + after;
        // The window adds up to half its size. Longer waves count more, by the root of their length.
        let gain = length.sqrt() / (size / 2.0);
        let part = |i: usize, wave: fn(f64) -> f64| {
            let window = 0.5 - 0.5 * (TAU * i as f64 / size).cos();
            (window * gain * wave(TAU * pitch / RATE as f64 * (i as f64 - before))) as f32
        };
        let wave = |f: fn(f64) -> f64| (0..size as usize).map(|i| part(i, f)).collect();
        Self { cos: wave(f64::cos), sin: wave(f64::sin) }
    }

    /// Loudness around `at`. The sound counts as silent outside of `y`.
    fn heard(&self, y: &[f32], at: usize) -> f32 {
        let middle = self.cos.len().div_ceil(2);
        let skip = middle.saturating_sub(at).min(self.cos.len());
        let y = &y[(at + skip - middle).min(y.len())..];
        dot(&self.cos[skip..], y).hypot(dot(&self.sin[skip..], y))
    }
}

/// Stops at the shorter one.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    let ((a, a_rest), (b, b_rest)) = (a[..n].as_chunks::<LANES>(), b[..n].as_chunks::<LANES>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    let mut sums = [0.0f32; LANES];
    for (a, b) in a.iter().zip(b) {
        for i in 0..LANES {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// The excerpts of a song, one after the other.
pub struct Pictures {
    waves: Vec<Wave>,
    /// [`NOTES`] values per moment.
    moments: Vec<[f32; NOTES]>,
}

impl Pictures {
    pub fn new() -> Self {
        Self { waves: (0..NOTES).map(Wave::new).collect(), moments: vec![] }
    }

    pub fn add(&mut self, y: &[f32]) {
        let count = 1 + y.len() / HOP;
        let part = count.div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()));
        let from = self.moments.len();
        self.moments.resize(from + count, [0.0; NOTES]);
        let waves = &self.waves;
        std::thread::scope(|s| {
            for (i, moments) in self.moments[from..].chunks_mut(part).enumerate() {
                s.spawn(move || {
                    for (k, moment) in moments.iter_mut().enumerate() {
                        *moment = std::array::from_fn(|n| waves[n].heard(y, (i * part + k) * HOP).ln_1p());
                    }
                });
            }
        });
    }

    pub fn is_empty(&self) -> bool {
        self.moments.is_empty()
    }

    /// All moments of the lowest note, then of the next one.
    pub fn rows(&self) -> Vec<f32> {
        (0..NOTES).flat_map(|n| self.moments.iter().map(move |m| m[n])).collect()
    }
}
