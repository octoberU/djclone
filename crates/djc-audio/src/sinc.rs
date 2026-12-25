//! Windowed sinc interpolation, for resampling at any ratio.

use std::f64::consts::PI;

/// Filter length to each side, in samples.
pub(crate) const HALF: isize = 16;
const WIDTH: usize = 2 * HALF as usize;
/// Positions between two samples with their own weights in the table.
const PHASES: usize = 512;

/// Weight table for reading `step` samples at a time. Lowpassed for steps above 1, against aliasing.
pub(crate) struct Sinc(Vec<f32>);

impl Sinc {
    pub fn new(step: f64) -> Self {
        let cutoff = (1.0 / step).min(1.0) * 0.95;
        let mut table = vec![0f32; (PHASES + 1) * WIDTH];
        for (p, row) in table.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (k, v) in row.iter_mut().enumerate() {
                let x = (k as isize - HALF + 1) as f64 - p as f64 / PHASES as f64;
                let w = 0.5 + 0.5 * (PI * x / HALF as f64).clamp(-PI, PI).cos();
                let a = PI * x * cutoff;
                let h = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a } * w;
                sum += h;
                *v = h as f32;
            }
            row.iter_mut().for_each(|v| *v /= sum as f32);
        }
        Self(table)
    }

    /// The weights around a place between two samples. The first belongs to the sample `HALF - 1` before it.
    #[inline]
    pub fn row(&self, between: f64) -> &[f32; WIDTH] {
        let first = (between * PHASES as f64).round() as usize * WIDTH;
        self.0[first..first + WIDTH].try_into().expect("a whole row")
    }

    /// Silent outside the recording.
    pub fn at(&self, frames: &[[f32; 2]], pos: f64) -> [f32; 2] {
        let base = pos.floor();
        let row = self.row(pos - base);
        let first = base as isize - HALF + 1;
        let mut out = [0f32; 2];
        for (k, h) in row.iter().enumerate() {
            if let Some(f) = usize::try_from(first + k as isize).ok().and_then(|j| frames.get(j)) {
                out[0] += f[0] * h;
                out[1] += f[1] * h;
            }
        }
        out
    }
}
