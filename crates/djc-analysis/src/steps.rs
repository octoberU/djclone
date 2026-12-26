//! What a recording does in every 16th.

use djc_audio::Clip;
use realfft::RealFftPlanner;

const WINDOW: usize = 1024;
const HOP: usize = 256;

/// One value per step. All are 1 for the loud, or the clear, ones.
pub struct Steps {
    pub loud: Vec<f32>,
    /// Loudness of the first 50 ms of the step.
    pub start: Vec<f32>,
    /// How clearly something begins there.
    pub hit: Vec<f32>,
    /// Root mean square of the loud steps.
    pub level: f32,
}

impl Steps {
    /// `count` steps of `length` seconds, the first one at `from`.
    pub fn new(clip: &Clip, from: f64, length: f64, count: usize) -> Self {
        let mono: Vec<f32> = clip.frames.iter().map(|f| (f[0] + f[1]) * 0.5).collect();
        let rate = clip.rate as f64;
        let power = |a: f64, b: f64| {
            let place = |t: f64| ((t * rate).round().max(0.0) as usize).min(mono.len());
            let part = &mono[place(a)..place(b).max(place(a))];
            (part.iter().map(|v| v * v).sum::<f32>() / part.len().max(1) as f32).sqrt()
        };
        let at = |i: usize| from + i as f64 * length;
        let mut loud: Vec<f32> = (0..count).map(|i| power(at(i), at(i + 1))).collect();
        let mut start: Vec<f32> = (0..count).map(|i| power(at(i), at(i) + 0.05)).collect();
        let flux = flux(&mono);
        let hop = |t: f64| (t * rate - WINDOW as f64 / 2.0) / HOP as f64;
        let mut hit: Vec<f32> = (0..count)
            .map(|i| {
                // A little before and after, as nobody sings exactly on the beat.
                let place = |t: f64| (hop(t).round().max(0.0) as usize).min(flux.len());
                flux[place(at(i) - 0.025)..place(at(i) + 0.03)].iter().copied().fold(0.0, f32::max)
            })
            .collect();
        let level = most(&loud);
        for (values, top) in [(&mut loud, level), (&mut start, level)] {
            values.iter_mut().for_each(|v| *v /= top.max(1e-4));
        }
        let top = most(&hit).max(1e-3);
        hit.iter_mut().for_each(|v| *v /= top);
        Self { loud, start, hit, level }
    }
}

/// The 95th percentile.
fn most(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() * 95 / 100).copied().unwrap_or(0.0)
}

/// How much louder all frequencies get from one hop to the next.
fn flux(mono: &[f32]) -> Vec<f32> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let window: Vec<f32> =
        (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect();
    let (mut input, mut spectrum) = (fft.make_input_vec(), fft.make_output_vec());
    let mut before = vec![0.0f32; spectrum.len()];
    let mut out = Vec::with_capacity(mono.len() / HOP);
    for frame in mono.windows(WINDOW).step_by(HOP) {
        input.iter_mut().zip(frame).zip(&window).for_each(|((o, x), w)| *o = x * w);
        fft.process(&mut input, &mut spectrum).expect("buffer sizes match the plan");
        let mut rise = 0.0;
        for (bin, old) in spectrum.iter().zip(&mut before) {
            // Logarithmic, so that loud notes do not hide quiet ones, but silence stays silent.
            let size = (0.4 * bin.norm()).ln_1p();
            rise += (size - *old).max(0.0);
            *old = size;
        }
        out.push(rise);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::clicks;

    #[test]
    fn beats_stand_out_from_what_is_between_them() {
        // 120 BPM: a click on every fourth step.
        let clip = clicks(120.0, 0.5, 20.0);
        let s = Steps::new(&clip, 0.5, 0.125, 140);
        for i in 4..132 {
            if i % 4 == 0 {
                assert!(s.hit[i] > 0.6 && s.start[i] > 0.8, "step {i}: {} {}", s.hit[i], s.start[i]);
            } else {
                assert!(s.hit[i] < 0.3 && s.loud[i] < 0.3, "step {i}: {} {}", s.hit[i], s.loud[i]);
            }
        }
        assert!(s.level > 0.0);
        // Past the end there is nothing.
        let late = Steps::new(&clip, 19.0, 0.125, 40);
        assert_eq!((late.loud[39], late.hit[39]), (0.0, 0.0));
    }
}
