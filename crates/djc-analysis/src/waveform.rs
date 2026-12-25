use djc_audio::Clip;

/// Samples per bucket at the finest level: about a millisecond.
const BUCKET: usize = 64;
/// Buckets that make up one bucket of the next level.
const GROUP: usize = 4;

/// Lowest and highest samples of a recording at several levels of detail, for drawing it at any zoom.
#[derive(Clone, Debug)]
pub struct Waveform {
    rate: f64,
    frames: usize,
    /// Finest first. The last one has a single bucket.
    levels: Vec<Vec<(f32, f32)>>,
}

/// Nothing seen yet.
const NONE: (f32, f32) = (f32::INFINITY, f32::NEG_INFINITY);

fn join(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0.min(b.0), a.1.max(b.1))
}

impl Waveform {
    pub fn new(clip: &Clip) -> Self {
        Self::mix(&[clip])
    }

    /// The sum of several stems. They may differ in length but not in sample rate.
    pub fn mix(clips: &[&Clip]) -> Self {
        let rate = clips.first().map_or(1, |c| c.rate.max(1));
        debug_assert!(clips.iter().all(|c| c.rate.max(1) == rate), "stems have different sample rates");
        let frames = clips.iter().map(|c| c.frames.len()).max().unwrap_or(0);
        let finest = (0..frames.div_ceil(BUCKET)).map(|i| {
            let from = i * BUCKET;
            let mut sum = [[0.0f32; 2]; BUCKET];
            for c in clips {
                let part = c.frames.get(from..).unwrap_or(&[]);
                sum.iter_mut().zip(part).for_each(|(s, f)| *s = [s[0] + f[0], s[1] + f[1]]);
            }
            let (low, high) = sum[..BUCKET.min(frames - from)].iter().flatten().fold(NONE, |a, &v| join(a, (v, v)));
            (low.clamp(-1.0, 1.0), high.clamp(-1.0, 1.0))
        });
        let mut levels: Vec<Vec<_>> = vec![finest.collect()];
        while let Some(last) = levels.last().filter(|l| l.len() > 1) {
            let next = last.chunks(GROUP).map(|g| g.iter().copied().fold(NONE, join)).collect();
            levels.push(next);
        }
        Self { rate: rate as f64, frames, levels }
    }

    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.rate
    }

    /// Lowest and highest sample between two times, -1 to 1. (0, 0) outside the recording or for an empty range.
    /// Rounded outwards to whole buckets, up to 1.5 ms on each side.
    pub fn range(&self, from: f64, to: f64) -> (f32, f32) {
        let bucket = |t: f64| t * self.rate / BUCKET as f64;
        // The cast saturates at 0 for times before the start.
        let (mut a, mut b) = (bucket(from).floor() as usize, (bucket(to).ceil() as usize).min(self.levels[0].len()));
        if from >= to || a >= b {
            return (0.0, 0.0);
        }
        let mut out = NONE;
        for level in &self.levels {
            // Take the buckets that do not fill a group. The next level has the others.
            while a < b && a % GROUP != 0 {
                out = join(out, level[a]);
                a += 1;
            }
            while a < b && b % GROUP != 0 {
                b -= 1;
                out = join(out, level[b]);
            }
            if a >= b {
                break;
            }
            (a, b) = (a / GROUP, b / GROUP);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Dice, noise};

    /// Noise that swells and fades, so ranges differ.
    fn swell(seconds: f64, seed: u64) -> Clip {
        let mut clip = noise(seconds, seed);
        let n = clip.frames.len() as f32;
        clip.frames.iter_mut().enumerate().for_each(|(i, f)| *f = [f[0] * (i as f32 / n * 40.0).sin(), f[1] * 0.3]);
        clip
    }

    fn slow(sum: &[[f32; 2]], from: usize, to: usize) -> (f32, f32) {
        sum[from.min(sum.len())..to.min(sum.len())]
            .iter()
            .flatten()
            .fold(NONE, |a, &v| join(a, (v.clamp(-1.0, 1.0), v.clamp(-1.0, 1.0))))
    }

    /// The result must cover the whole range, and nothing further away than one bucket.
    fn compare(w: &Waveform, sum: &[[f32; 2]], rate: f64) {
        let mut dice = Dice(99);
        let length = sum.len() as f64 / rate;
        assert!((w.seconds() - length).abs() < 1e-9);
        for _ in 0..3000 {
            let from = dice.roll() * length;
            // From a millisecond to the whole length, evenly on a log scale.
            let to = (from + 0.001 * (length / 0.001).powf(dice.roll())).min(length);
            let (a, b) = ((from * rate) as usize, (to * rate).ceil() as usize);
            let (inside, outside) = (slow(sum, a + 1, b - 1), slow(sum, a.saturating_sub(BUCKET), b + BUCKET));
            let got = w.range(from, to);
            assert!(got.0 <= inside.0 && got.1 >= inside.1, "{from}..{to}: {got:?} misses part of {inside:?}");
            assert!(got.0 >= outside.0 && got.1 <= outside.1, "{from}..{to}: {got:?} is more than {outside:?}");
        }
        assert_eq!(w.range(-1.0, length + 1.0), slow(sum, 0, sum.len()));
    }

    #[test]
    fn ranges_match_the_samples() {
        for seconds in [0.0001, 0.01, 1.0, 7.3] {
            let clip = swell(seconds, 3);
            let w = Waveform::new(&clip);
            assert_eq!(w.range(0.0, seconds), slow(&clip.frames, 0, clip.frames.len()));
            if seconds >= 1.0 {
                compare(&w, &clip.frames, clip.rate as f64);
            }
        }
    }

    #[test]
    fn stems_of_different_lengths_add_up() {
        let clips = [swell(2.0, 1), swell(3.7, 2), swell(0.4, 3), Clip { rate: 48_000, frames: vec![] }];
        let mut sum = vec![[0.0f32; 2]; clips[1].frames.len()];
        for c in &clips {
            sum.iter_mut().zip(&c.frames).for_each(|(s, f)| *s = [s[0] + f[0], s[1] + f[1]]);
        }
        compare(&Waveform::mix(&clips.each_ref()), &sum, 48_000.0);
    }

    #[test]
    fn nothing_is_flat_and_loud_is_cut_off() {
        let loud = Clip { rate: 48_000, frames: vec![[3.0, -2.0]; 48_000] };
        let w = Waveform::new(&loud);
        assert_eq!(w.range(0.2, 0.3), (-1.0, 1.0));
        for (from, to) in
            [(-2.0, -1.0), (-1.0, 0.0), (1.0, 2.0), (0.5, 0.5), (0.6, 0.5), (f64::NAN, f64::NAN), (5.0, f64::INFINITY)]
        {
            assert_eq!(w.range(from, to), (0.0, 0.0), "{from}..{to}");
        }
        for empty in [Waveform::mix(&[]), Waveform::new(&Clip::default())] {
            assert_eq!((empty.seconds(), empty.range(0.0, 1.0)), (0.0, (0.0, 0.0)));
        }
    }
}
