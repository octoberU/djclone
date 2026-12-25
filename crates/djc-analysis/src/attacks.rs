//! Moves beats to where sounds start, to the millisecond.

use djc_audio::Clip;
use realfft::RealFftPlanner;

const PIECE: usize = 512;
const RANGES: usize = 24;
/// Milliseconds a beat may be moved either way.
const REACH: i64 = 20;
/// Beats on each side that are averaged with one.
const NEAR: usize = 8;

/// How fast a recording gets louder, one value per millisecond.
pub struct Attacks {
    rise: Vec<f32>,
    /// Half a window, in seconds.
    middle: f64,
}

impl Attacks {
    pub fn new(clip: &Clip) -> Self {
        let mono: Vec<f32> = clip.frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
        let hop = clip.rate as f64 / 1000.0;
        let count = (mono.len().saturating_sub(PIECE) as f64 / hop) as usize;
        let window: Vec<f32> =
            (0..PIECE).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / PIECE as f32).cos()).collect();
        let mut edges: Vec<usize> =
            (0..=RANGES).map(|i| (PIECE as f64 / 2.0).powf(i as f64 / RANGES as f64) as usize).collect();
        edges.dedup();
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(PIECE);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let part = count.div_ceil(threads).max(1);
        let level = |i: usize, input: &mut Vec<f32>, spectrum: &mut Vec<_>| -> Vec<f32> {
            input.iter_mut().zip(&mono[(i as f64 * hop) as usize..]).zip(&window).for_each(|((o, x), w)| *o = x * w);
            fft.process(input, spectrum).expect("buffer sizes match the plan");
            edges
                .windows(2)
                .map(|e| {
                    (1.0 + 50.0
                        * spectrum[e[0]..e[1]]
                            .iter()
                            .map(|b: &realfft::num_complex::Complex<f32>| b.norm())
                            .sum::<f32>()
                        / (e[1] - e[0]) as f32)
                        .ln()
                })
                .collect()
        };
        let levels: Vec<Vec<f32>> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..count)
                .step_by(part)
                .map(|from| {
                    let (level, fft) = (&level, &fft);
                    s.spawn(move || {
                        let (mut input, mut spectrum) = (fft.make_input_vec(), fft.make_output_vec());
                        (from..(from + part).min(count))
                            .map(|i| level(i, &mut input, &mut spectrum))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().expect("listening does not panic")).collect()
        });
        let mut rise = vec![0.0; count];
        for (i, w) in levels.windows(5).enumerate() {
            rise[i + 2] = w[0].iter().zip(&w[4]).map(|(a, b)| (b - a).max(0.0)).sum();
        }
        Self { rise, middle: PIECE as f64 / 2.0 / clip.rate as f64 }
    }

    /// The values within `REACH` of a time.
    fn around(&self, at: f64) -> [f32; 2 * REACH as usize + 1] {
        let center = ((at - self.middle) * 1000.0).round() as i64;
        std::array::from_fn(|i| {
            usize::try_from(center + i as i64 - REACH).ok().and_then(|j| self.rise.get(j)).copied().unwrap_or(0.0)
        })
    }

    /// Offset of the strongest attack in milliseconds, given the sum of [`Self::around`] over several beats.
    fn best(sum: &[f32]) -> i64 {
        // Slightly blurred, because beats vary by a few milliseconds.
        let blurred = |i: usize| {
            (0..7)
                .map(|k| {
                    [0.15, 0.5, 0.85, 1.0, 0.85, 0.5, 0.15][k]
                        * (i + k).checked_sub(3).and_then(|j| sum.get(j)).copied().unwrap_or(0.0)
                })
                .sum::<f32>()
        };
        (0..sum.len())
            .max_by(|&a, &b| {
                blurred(a).total_cmp(&blurred(b)).then((b as i64 - REACH).abs().cmp(&(a as i64 - REACH).abs()))
            })
            .map_or(0, |i| i as i64 - REACH)
    }

    /// Moves each beat to the attacks around it, averaged over its neighbours.
    pub(crate) fn pull(&self, beats: &mut [f64]) {
        let found: Vec<_> = beats.iter().map(|&b| self.around(b)).collect();
        for (i, beat) in beats.iter_mut().enumerate() {
            let mut sum = [0.0; 2 * REACH as usize + 1];
            for (j, f) in found.iter().enumerate().take(i + NEAR + 1).skip(i.saturating_sub(NEAR)) {
                let weight = (-0.5 * ((j as f32 - i as f32) / (NEAR as f32 / 2.0)).powi(2)).exp();
                sum.iter_mut().zip(f).for_each(|(s, v)| *s += v * weight);
            }
            *beat += Self::best(&sum) as f64 / 1000.0;
        }
    }

    /// The same for a steady beat, which moves as a whole. Returns the new phase.
    pub(crate) fn nudge(&self, phase: f64, beat: f64) -> f64 {
        let mut sum = [0.0; 2 * REACH as usize + 1];
        let count = (self.rise.len() as f64 / 1000.0 / beat) as usize;
        for i in 0..count {
            sum.iter_mut().zip(self.around(phase + i as f64 * beat)).for_each(|(s, v)| *s += v);
        }
        phase + Self::best(&sum) as f64 / 1000.0
    }
}
