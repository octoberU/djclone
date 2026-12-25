//! Tempo and downbeat of a recording. Assumes one steady tempo, as nearly all electronic music has.

use crate::Onsets;
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct Beat {
    pub bpm: f64,
    /// Time of the first downbeat.
    pub offset: f64,
    /// Onsets on the beat compared with the average over all phases. Below about 1.3 it is a guess.
    pub clarity: f32,
}

/// Strength and phase of one frequency in the onsets (a single DFT bin).
fn pulse(v: &[f32], per_second: f64, hz: f64) -> (f64, f64) {
    let w = TAU * hz / per_second;
    let (sin, cos) = w.sin_cos();
    let (mut c, mut s, mut re, mut im) = (1.0f64, 0.0f64, 0.0, 0.0);
    for &x in v {
        re += x as f64 * c;
        im += x as f64 * s;
        (c, s) = (c * cos - s * sin, s * cos + c * sin);
    }
    (re.hypot(im) / v.len() as f64, im.atan2(re))
}

/// The ten tempos that fit the whole track best, strongest first: bpm, and the strength of its beat, half beat and
/// quarter beat.
pub fn rank(o: &Onsets) -> Vec<(f64, [f64; 3])> {
    let mut v = o.total();
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    v.iter_mut().for_each(|x| *x -= mean);
    let at = |bpm: f64| (bpm, [1.0, 2.0, 4.0].map(|k| pulse(&v, o.rate, bpm / 60.0 * k).0));
    let mut all: Vec<_> = (0..=7000).map(|i| at(60.0 + i as f64 * 0.02)).collect();
    all.sort_by(|a, b| b.1.iter().sum::<f64>().total_cmp(&a.1.iter().sum()));
    let mut best: Vec<(f64, [f64; 3])> = vec![];
    for c in all {
        if best.len() < 10 && best.iter().all(|b| (b.0 - c.0).abs() > 0.8) {
            best.push(c);
        }
    }
    best
}

/// How far a tempo stands out from chance. Clarity alone is not enough, because in half a minute of noise some tempo
/// always fits. Measured: noise stays below 2.5, five seconds of steady music reach 6, whole songs 30 and more.
pub fn evidence(o: &Onsets, bpm: f64) -> f64 {
    let mut v = o.total();
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    v.iter_mut().for_each(|x| *x -= mean);
    let power = v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64;
    let found = [1.0, 2.0, 4.0].iter().map(|k| pulse(&v, o.rate, bpm / 60.0 * k).0.powi(2)).sum::<f64>();
    (found * v.len() as f64 / power.max(1e-12)).sqrt()
}

/// Finds the tempo and the first bar. Autocorrelation can be wrong for fast or busy songs, so an unclear result is
/// compared with the best three of [`rank`].
pub fn find_beat(o: &Onsets, known_bpm: Option<f64>) -> Beat {
    let first = fit_beat(o, known_bpm);
    if known_bpm.is_some() || first.clarity >= 1.5 {
        return first;
    }
    rank(o)
        .iter()
        .take(3)
        .map(|(bpm, _)| fit_beat(o, Some((bpm * 50.0).round() / 50.0)))
        .chain([first])
        .max_by(|a, b| a.clarity.total_cmp(&b.clarity))
        .unwrap_or(first)
}

fn fit_beat(o: &Onsets, known_bpm: Option<f64>) -> Beat {
    let mut v = o.total();
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    v.iter_mut().for_each(|x| *x -= mean);
    // Autocorrelation.
    let similar = |lag: f64| {
        let lag = lag.round() as usize;
        if lag + 1 >= v.len() {
            0.0
        } else {
            v.iter().zip(&v[lag..]).map(|(a, b)| (a * b) as f64).sum::<f64>() / (v.len() - lag) as f64
        }
    };
    let coarse = known_bpm.unwrap_or_else(|| {
        let score = |bpm: f64| {
            let lag = o.rate * 60.0 / bpm;
            // Prefer tempos near 120, to choose between half and double time.
            let taste = (-0.5 * ((bpm / 122.0).log2() / 0.45).powi(2)).exp();
            (similar(lag) + 0.6 * similar(lag * 2.0) + 0.6 * similar(lag * 4.0)) * taste
        };
        (0..=260).map(|i| 65.0 + i as f64 * 0.5).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap()
    });
    // Over a whole song a slightly wrong tempo drifts, so this has a sharp peak at the exact one.
    let exact = |bpm: f64| [1.0, 2.0, 4.0].iter().map(|k| pulse(&v, o.rate, bpm / 60.0 * k).0).sum::<f64>();
    let search = |middle: f64, width: f64, step: f64| {
        let n = (width / step) as i32;
        (-n..=n).map(|i| middle + i as f64 * step).max_by(|a, b| exact(*a).total_cmp(&exact(*b))).unwrap()
    };
    let mut bpm = known_bpm.unwrap_or_else(|| search(search(coarse, coarse * 0.02, 0.05), 0.05, 0.004));
    // Music software defaults to whole numbers.
    if (bpm - bpm.round()).abs() < 0.03 {
        bpm = bpm.round();
    }
    let beat = 60.0 / bpm;
    let on = |phase: f64| {
        (0..((v.len() as f64 / o.rate - phase) / beat) as usize)
            .map(|i| Onsets::peak(&v, o.index(phase + i as f64 * beat), 0.6))
            .sum::<f32>()
    };
    let rough = pulse(&v, o.rate, 1.0 / beat).1 / TAU * beat + o.start;
    // Onsets between beats shift the rough phase, so try all phases.
    let phase = (0..240)
        .map(|i| rough + i as f64 / 240.0 * beat)
        .max_by(|a, b| on(*a).total_cmp(&on(*b)))
        .unwrap()
        .rem_euclid(beat);
    let clarity =
        (on(phase) + mean) / ((0..8).map(|i| on(phase + i as f64 / 8.0 * beat)).sum::<f32>() / 8.0 + mean).max(1e-3);

    // The bar starts on the beat with the strongest bass and the largest change in level.
    let bars = ((v.len() as f64 / o.rate - phase) / beat / 4.0) as usize;
    let weight = |b: usize| {
        (0..bars)
            .map(|i| {
                let at = o.index(phase + (i * 4 + b) as f64 * beat);
                let change = |band: &[f32]| {
                    let mean = |from: f64, to: f64| Onsets::mean(band, from, to);
                    (mean(at, at + 2.0 * beat * o.rate) - mean(at - 2.0 * beat * o.rate, at)).abs()
                };
                Onsets::peak(&o.bands[0], at, 2.0) + 2.0 * o.level.iter().map(|l| change(l)).sum::<f32>()
            })
            .sum::<f32>()
    };
    let first = (0..4).max_by(|a, b| weight(*a).total_cmp(&weight(*b)).then(b.cmp(a))).unwrap();
    Beat { bpm, offset: phase + first as f64 * beat, clarity }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{band, noise};

    #[test]
    fn tempo_and_start_are_found_to_a_few_milliseconds() {
        for (bpm, offset) in [(128.0, 0.35), (93.5, 0.1), (150.0, 1.2)] {
            let found = find_beat(&Onsets::new(&band(bpm, offset)), None);
            assert!((found.bpm - bpm).abs() < 0.03, "{bpm}: {found:?}");
            let b = 60.0 / bpm;
            let error = (found.offset - offset + b / 2.0).rem_euclid(b) - b / 2.0;
            assert!(error.abs() < 0.012, "{bpm} is off by {error}: {found:?}");
            assert!(found.clarity > 1.3, "{found:?}");
        }
    }

    #[test]
    fn evidence_tells_music_from_noise() {
        assert!(evidence(&Onsets::new(&band(128.0, 0.35)), 128.0) > 20.0);
        for seed in 1..=3 {
            let o = Onsets::new(&noise(10.0, seed * 7919));
            assert!(evidence(&o, find_beat(&o, None).bpm) < 3.0);
        }
    }
}
