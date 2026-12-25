//! Time stretching: a phase vocoder with identity phase locking (Laroche and Dolson), with some additions for whole
//! songs:
//!
//! * Three frequency bands with their own window size: long for the bass, short for cymbals.
//! * Around each drum hit the speed is 1 and the phases are reset, so hits stay sharp and in time. The parts between
//!   the hits are stretched more to make up for it.
//! * Both channels are rotated by the same phase, which keeps the stereo image.

use crate::Clip;
use crate::sinc::Sinc;
use realfft::RealFftPlanner;
use realfft::num_complex::Complex;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};

type C = Complex<f32>;
type Stereo = [f32; 2];

/// Crossover frequencies in hertz, and the width of each crossover.
const EDGES: [f32; 2] = [500.0, 4000.0];
const SLOPE: [f32; 2] = [100.0, 400.0];
/// Window size for each band in samples, chosen for 48 kHz.
const PIECES: [usize; 3] = [4096, 2048, 1024];
/// Windows that overlap at any time.
const OVERLAP: usize = 4;

/// Changes the tempo and keeps the pitch, or shifts it by `semitones`.
///
/// `knots` are pairs of seconds in the recording and in the result, linear in between. They start at (0, 0), and the
/// last one sets the length of the result. `None` when `stop` was set.
pub fn stretch(clip: &Clip, knots: &[(f64, f64)], semitones: i32, rate: u32, stop: &AtomicBool) -> Option<Clip> {
    // Resampling shifts the pitch. The stretching then also undoes the change in length.
    let raise = (semitones as f64 / 12.0).exp2();
    let source = resample(&clip.frames, clip.rate as f64 * raise / rate as f64);
    // Speed 1 before the start, so that all three bands start in phase.
    let lead = (-(PIECES[0] as f64), -(PIECES[0] as f64));
    let map = Map(std::iter::once(lead)
        .chain(knots.iter().map(|&(a, b)| (a / raise * rate as f64, b * rate as f64)))
        .collect());
    let length = knots.last().map_or(0.0, |k| (k.1 * rate as f64).round()) as usize;

    let hits = hits(&source, rate);
    let map = map.pinned(&hits, rate as f64);
    let ranges = split(source, rate);
    let parts = std::thread::scope(|s| {
        let jobs: Vec<_> = ranges
            .iter()
            .zip(PIECES)
            .enumerate()
            .map(|(i, (range, piece))| {
                let (map, hits) = (&map, &hits);
                s.spawn(move || vocode(range, map, hits, i == 0, piece, length, rate, stop))
            })
            .collect();
        jobs.into_iter().map(|j| j.join().expect("stretching does not panic")).collect::<Option<Vec<_>>>()
    })?;
    let mut parts = parts.into_iter();
    let mut frames = parts.next()?;
    for part in parts {
        frames.iter_mut().zip(part).for_each(|(f, p)| *f = [f[0] + p[0], f[1] + p[1]]);
    }
    Some(Clip { rate, frames })
}

/// Changes the tempo and the pitch, like a record player. Takes the same `knots` as [`stretch`].
pub fn respeed(clip: &Clip, knots: &[(f64, f64)], rate: u32) -> Clip {
    let mut frames = vec![];
    for w in knots.windows(2) {
        let ((from, start), (to, end)) = (w[0], w[1]);
        let step = (to - from) / (end - start) * clip.rate as f64 / rate as f64;
        let sinc = Sinc::new(step);
        let first = frames.len();
        let count = ((end * rate as f64).round() as usize).saturating_sub(first);
        // Knots rarely fall on a sample, so start from the exact position.
        let skipped = first as f64 - start * rate as f64;
        frames.extend((0..count).map(|i| sinc.at(&clip.frames, from * clip.rate as f64 + (i as f64 + skipped) * step)));
    }
    Clip { rate, frames }
}

fn resample(frames: &[Stereo], step: f64) -> Vec<Stereo> {
    if step == 1.0 {
        return frames.to_vec();
    }
    let sinc = Sinc::new(step);
    (0..(frames.len() as f64 / step).ceil() as usize).map(|i| sinc.at(frames, i as f64 * step)).collect()
}

/// Pairs of positions in the recording and in the result, in samples.
struct Map(Vec<(f64, f64)>);

impl Map {
    /// Linear. Extrapolates beyond the ends.
    fn cross(&self, v: f64, of: impl Fn(&(f64, f64)) -> (f64, f64)) -> f64 {
        let i = self.0.partition_point(|k| of(k).0 <= v).clamp(1, self.0.len() - 1);
        let (a, b) = (of(&self.0[i - 1]), of(&self.0[i]));
        a.1 + (v - a.0) * (b.1 - a.1) / (b.0 - a.0)
    }
    fn heard_at(&self, source: f64) -> f64 {
        self.cross(source, |k| *k)
    }
    fn source_at(&self, heard: f64) -> f64 {
        self.cross(heard, |k| (k.1, k.0))
    }

    /// Sets the speed around each hit to 1. Weak hits are skipped where too little room is left between them.
    fn pinned(self, hits: &[Hit], rate: f64) -> Map {
        // 10 ms before the hit and 22 ms after it.
        let (before, after) = (0.010 * rate, 0.022 * rate);
        let mut order: Vec<&Hit> = hits.iter().collect();
        order.sort_by(|a, b| b.strength.total_cmp(&a.strength));
        let mut pins: Vec<(f64, f64)> = vec![];
        for hit in order {
            let pin = (hit.at as f64, self.heard_at(hit.at as f64));
            let i = pins.partition_point(|p| p.0 < pin.0);
            let fits = |a: (f64, f64), b: (f64, f64)| {
                let (source, heard) = (b.0 - a.0 - before - after, b.1 - a.1 - before - after);
                heard > 0.0 && source > 0.0 && (0.4..=2.5).contains(&(source / heard))
            };
            if (i == 0 || fits(pins[i - 1], pin)) && (i == pins.len() || fits(pin, pins[i])) {
                pins.insert(i, pin);
            }
        }
        let mut knots: Vec<(f64, f64)> =
            pins.iter().flat_map(|p| [(p.0 - before, p.1 - before), (p.0 + after, p.1 + after)]).collect();
        // Keep the original knots, except those close to a hit.
        let free = |k: &&(f64, f64)| pins.iter().all(|p| k.0 < p.0 - before * 2.0 || k.0 > p.0 + after * 2.0);
        knots.extend(self.0.iter().filter(free));
        knots.sort_by(|a, b| a.0.total_cmp(&b.0));
        knots.dedup_by(|b, a| b.0 - a.0 < 1.0 || b.1 - a.1 < 1.0);
        if knots.len() < 2 { self } else { Map(knots) }
    }
}

/// The start of a drum hit or another sudden sound.
struct Hit {
    /// In samples.
    at: usize,
    strength: f32,
    /// There is an attack in the bass too.
    low: bool,
}

/// Finds drum hits: power rises in many bins at once. A new note only raises a few.
fn hits(x: &[Stereo], rate: u32) -> Vec<Hit> {
    const PIECE: usize = 512;
    const HOP: usize = 128;
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(PIECE);
    let window = hann(PIECE);
    let (mut input, mut spectrum) = (fft.make_input_vec(), fft.make_output_vec());
    let lows = 1..(EDGES[0] / rate as f32 * PIECE as f32) as usize + 2;
    // Power spectra of the last two windows. `past[0]` is the older one.
    let mut past = [vec![0f32; spectrum.len()], vec![0f32; spectrum.len()]];
    let (mut rising, mut low) = (vec![], vec![]);
    for frame in x.windows(PIECE).step_by(HOP) {
        input.iter_mut().zip(frame).zip(&window).for_each(|((o, f), w)| *o = (f[0] + f[1]) * w);
        fft.process(&mut input, &mut spectrum).expect("buffer sizes match the plan");
        let power: Vec<f32> = spectrum.iter().map(|b| b.norm_sqr()).collect();
        // 1e-3 is about -60 dB.
        let up = |k: usize| power[k] > 2.0 * past[0][k] + 1e-3;
        rising.push((1..power.len()).filter(|&k| up(k)).count() as f32 / power.len() as f32);
        let sum = |p: &[f32]| p[lows.clone()].iter().sum::<f32>();
        low.push(sum(&power) > 3.0 * sum(&past[0]) + 1e-2);
        past.swap(0, 1);
        past[1] = power;
    }
    const REACH: usize = 8;
    let mut found = vec![];
    for (i, &v) in rising.iter().enumerate() {
        let around = &rising[i.saturating_sub(REACH)..(i + REACH + 1).min(rising.len())];
        if v > 0.4 && around.iter().all(|&o| o <= v) && found.last().is_none_or(|h: &Hit| h.at + REACH * HOP < i * HOP)
        {
            let near = i.saturating_sub(2)..(i + 5).min(low.len());
            found.push(Hit { at: i * HOP + PIECE / 2, strength: v, low: low[near].contains(&true) });
        }
    }
    found
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect()
}

/// Low, middle and high band. They add up to exactly the original.
fn split(x: Vec<Stereo>, rate: u32) -> [Vec<Stereo>; 3] {
    let minus = |a: &[Stereo], b: &[Stereo]| a.iter().zip(b).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect();
    let [low, below] = std::thread::scope(|s| {
        let jobs = [0, 1].map(|i| {
            let x = &x;
            s.spawn(move || lowpass(x, EDGES[i] / rate as f32, SLOPE[i] / rate as f32))
        });
        jobs.map(|j| j.join().expect("filtering does not panic"))
    });
    let (middle, high) = (minus(&below, &low), minus(&x, &below));
    [low, middle, high]
}

/// Linear phase FIR lowpass, delay removed. `edge` and `slope` are fractions of the sample rate.
fn lowpass(x: &[Stereo], edge: f32, slope: f32) -> Vec<Stereo> {
    // Half the length a Blackman window needs for this transition width.
    let half = (2.75 / slope) as usize;
    let taps = 2 * half + 1;
    let size = (4 * taps).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let (forward, back) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let mut kernel = forward.make_input_vec();
    for (i, k) in kernel[..taps].iter_mut().enumerate() {
        let t = i as f32 - half as f32;
        let sinc = if t == 0.0 { 2.0 * edge } else { (TAU * edge * t).sin() / (std::f32::consts::PI * t) };
        let turn = TAU * i as f32 / (taps - 1) as f32;
        *k = sinc * (0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos()) / size as f32;
    }
    let mut response = forward.make_output_vec();
    forward.process(&mut kernel, &mut response).expect("buffer sizes match the plan");

    let block = size - taps + 1;
    let mut out = vec![[0f32; 2]; x.len() + taps + block];
    let (mut time, mut spectrum) = (forward.make_input_vec(), forward.make_output_vec());
    for (n, piece) in x.chunks(block).enumerate() {
        for c in 0..2 {
            time.fill(0.0);
            time.iter_mut().zip(piece).for_each(|(t, f)| *t = f[c]);
            forward.process(&mut time, &mut spectrum).expect("buffer sizes match the plan");
            spectrum.iter_mut().zip(&response).for_each(|(s, r)| *s *= r);
            back.process(&mut spectrum, &mut time).expect("buffer sizes match the plan");
            out[n * block..].iter_mut().zip(&time).for_each(|(o, t)| o[c] += t);
        }
    }
    out.drain(..half);
    out.truncate(x.len());
    out
}

/// Stretches one band.
fn vocode(
    x: &[Stereo],
    map: &Map,
    hits: &[Hit],
    lows: bool,
    piece: usize,
    length: usize,
    rate: u32,
    stop: &AtomicBool,
) -> Option<Vec<Stereo>> {
    let hop = piece / OVERLAP;
    let half = (piece / 2) as isize;
    let window = hann(piece);
    let mut planner = RealFftPlanner::<f32>::new();
    let (forward, back) = (planner.plan_fft_forward(piece), planner.plan_fft_inverse(piece));
    let mut time = forward.make_input_vec();
    let bins = piece / 2 + 1;
    let blank = || [vec![C::default(); bins], vec![C::default(); bins]];
    // Spectra of this window, of the one a hop earlier in the recording, and of the last output.
    let (mut now, mut before, mut last) = (blank(), blank(), blank());
    let mut turn = vec![C::default(); bins];
    let mut out = vec![[0f32; 2]; length + 2 * piece];
    // Squared Hann windows at this overlap sum to 0.375 * OVERLAP. The inverse FFT scales by `piece`.
    let level = 1.0 / (0.375 * (OVERLAP * piece) as f32);

    let mut analyse = |center: isize, into: &mut [Vec<C>; 2]| {
        for (c, spectrum) in into.iter_mut().enumerate() {
            for (i, (t, w)) in time.iter_mut().zip(&window).enumerate() {
                *t = usize::try_from(center - half + i as isize).ok().and_then(|j| x.get(j)).map_or(0.0, |f| f[c] * w);
            }
            forward.process(&mut time, spectrum).expect("buffer sizes match the plan");
        }
    };
    // In the bass band a hit without bass resets only the bins above this. Those overlap with the next band and
    // have to stay in phase with it.
    let shared = if lows { ((EDGES[0] - SLOPE[0]) / rate as f32 * piece as f32) as usize } else { 0 };
    let starts: Vec<(f64, bool)> = hits.iter().map(|h| (map.heard_at(h.at as f64), h.low)).collect();
    let mut start = 0;
    let mut previous = isize::MIN;
    let mut result = back.make_output_vec();
    for k in -(OVERLAP as isize) / 2..=(length / hop + OVERLAP / 2) as isize {
        if k % 64 == 0 && stop.load(Ordering::Relaxed) {
            return None;
        }
        let heard = k * hop as isize;
        let center = map.source_at(heard as f64).round() as isize;
        if center - hop as isize == previous {
            std::mem::swap(&mut now, &mut before);
        } else {
            analyse(center - hop as isize, &mut before);
        }
        analyse(center, &mut now);

        // Reset the phases from this bin up, for the first window centered on a hit, which masks the jump.
        let mut fresh = if previous == isize::MIN { 0 } else { bins };
        previous = center;
        while let Some((_, low)) = starts.get(start).filter(|s| s.0 < heard as f64 + hop as f64 / 2.0) {
            fresh = fresh.min(if *low { 0 } else { shared });
            start += 1;
        }
        lock(&now, &before, &last, &mut turn);
        turn[fresh..].fill(C::new(1.0, 0.0));
        for c in 0..2 {
            last[c].iter_mut().zip(&now[c]).zip(&turn).for_each(|((y, x), t)| *y = x * t);
            let mut spectrum = last[c].clone();
            (spectrum[0].im, spectrum[bins - 1].im) = (0.0, 0.0);
            back.process(&mut spectrum, &mut result).expect("buffer sizes match the plan");
            let at = heard - half + piece as isize;
            out[at as usize..].iter_mut().zip(result.iter().zip(&window)).for_each(|(o, (r, w))| o[c] += r * w * level);
        }
    }
    out.drain(..piece);
    out.truncate(length);
    Some(out)
}

/// Phase rotation for each bin, so that it continues from the last output. All bins around a peak get the rotation
/// of the peak.
fn lock(now: &[Vec<C>; 2], before: &[Vec<C>; 2], last: &[Vec<C>; 2], turn: &mut [C]) {
    let bins = turn.len();
    let power: Vec<f32> = now[0].iter().zip(&now[1]).map(|(l, r)| l.norm_sqr() + r.norm_sqr()).collect();
    let peak = |k: usize| {
        (k.saturating_sub(2)..=(k + 2).min(bins - 1)).all(|j| power[j] < power[k] || j >= k && power[j] == power[k])
    };
    let turned = |k: usize| {
        let v = last[0][k] * before[0][k].conj() + last[1][k] * before[1][k].conj();
        let size = v.norm();
        if size > 1e-20 { v / size } else { C::new(1.0, 0.0) }
    };
    let mut from = 0;
    let mut open: Option<(usize, C)> = None;
    for k in (0..bins).filter(|&k| peak(k)) {
        if let Some((p, t)) = open {
            // The regions of two peaks meet at the quietest bin between them.
            let valley = (p..k).min_by(|a, b| power[*a].total_cmp(&power[*b])).unwrap_or(p) + 1;
            turn[from..valley].fill(t);
            from = valley;
        }
        open = Some((k, turned(k)));
    }
    turn[from..].fill(open.map_or(C::new(1.0, 0.0), |o| o.1));
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sound(seconds: f64, f: impl Fn(f64) -> f64) -> Clip {
        Clip {
            rate: RATE,
            frames: (0..(seconds * RATE as f64) as usize)
                .map(|i| {
                    let v = f(i as f64 / RATE as f64) as f32;
                    [v, v * 0.5]
                })
                .collect(),
        }
    }
    fn tone(hz: f64) -> impl Fn(f64) -> f64 {
        move |t| 0.5 * (std::f64::consts::TAU * hz * t).sin()
    }
    fn go(clip: &Clip, knots: &[(f64, f64)], semitones: i32) -> Clip {
        stretch(clip, knots, semitones, RATE, &AtomicBool::new(false)).unwrap()
    }
    /// Level of a tone, 1 for the level of [`tone`].
    fn amount(clip: &Clip, hz: f64) -> f64 {
        let middle = &clip.frames[clip.frames.len() / 4..clip.frames.len() * 3 / 4];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in middle.iter().enumerate() {
            let w = 1.0 - (std::f64::consts::TAU * i as f64 / middle.len() as f64).cos();
            let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin_cos();
            re += f[0] as f64 * w * cos;
            im += f[0] as f64 * w * sin;
        }
        4.0 * re.hypot(im) / middle.len() as f64
    }

    #[test]
    fn at_its_own_speed_nothing_changes() {
        let clip = sound(2.0, |t| {
            tone(200.0)(t)
                + 0.3 * tone(3000.0)(t) * (t * 9.0).sin()
                + if (t * 4.0).fract() < 0.01 { 0.4 * (t * 1e5).sin() } else { 0.0 }
        });
        let out = go(&clip, &[(0.0, 0.0), (2.0, 2.0)], 0);
        let worst = clip
            .frames
            .iter()
            .zip(&out.frames)
            .map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()))
            .fold(0.0, f32::max);
        assert!(out.frames.len() == clip.frames.len() && worst < 1e-3, "{worst}");
    }

    #[test]
    fn tones_keep_their_pitch_and_strength() {
        for hz in [55.0, 440.0, 505.0, 3990.0, 9000.0] {
            let clip = sound(4.0, tone(hz));
            for speed in [0.8, 1.1, 1.33] {
                let out = go(&clip, &[(0.0, 0.0), (4.0, 4.0 / speed)], 0);
                assert_eq!(out.frames.len(), (4.0 / speed * RATE as f64).round() as usize);
                let found = amount(&out, hz);
                assert!((found - 1.0).abs() < 0.03, "{hz} Hz at {speed}: {found}");
            }
        }
    }

    #[test]
    fn a_key_shift_moves_tones_and_a_record_does_too() {
        let clip = sound(4.0, tone(440.0));
        let higher = go(&clip, &[(0.0, 0.0), (4.0, 3.2)], 3);
        assert_eq!(higher.frames.len(), (3.2 * RATE as f64) as usize);
        assert!((amount(&higher, 440.0 * 2f64.powf(0.25)) - 1.0).abs() < 0.03);
        let record = respeed(&clip, &[(0.0, 0.0), (4.0, 3.2)], RATE);
        assert_eq!(record.frames.len(), higher.frames.len());
        assert!((amount(&record, 550.0) - 1.0).abs() < 0.01);
    }

    /// Start times of noise bursts, in seconds.
    fn starts(clip: &Clip) -> Vec<f64> {
        let mut found: Vec<f64> = vec![];
        for (i, f) in clip.frames.iter().enumerate() {
            let t = i as f64 / RATE as f64;
            if f[0].abs() > 0.12 && found.last().is_none_or(|l| t - l > 0.06) {
                found.push(t);
            }
        }
        found
    }

    #[test]
    fn hits_land_where_the_map_puts_them() {
        // Eight hits a second over a quiet chord, with two different speeds.
        let at: Vec<f64> = (1..60).map(|i| i as f64 * 0.125).collect();
        let clip = sound(8.0, |t| {
            let since = at.iter().rev().find(|&&a| a <= t).map_or(9.0, |a| t - a);
            let noise = ((t * RATE as f64).round() * 12.9898).sin() * 43_758.547;
            0.04 * (tone(220.0)(t) + tone(277.0)(t))
                + 0.5 * (noise.fract() * 2.0 - 1.0).clamp(-1.0, 1.0) * (-since * 60.0).exp()
        });
        let knots = [(0.0, 0.0), (4.0, 3.0), (8.0, 6.4)];
        let map = Map(knots.to_vec());
        for (name, out) in [("stretched", go(&clip, &knots, 0)), ("like a record", respeed(&clip, &knots, RATE))] {
            let found = starts(&out);
            assert_eq!(found.len(), at.len(), "{name}");
            for (a, f) in at.iter().zip(found) {
                let error = f - map.heard_at(*a);
                assert!(error.abs() < 0.003, "{name}: the hit at {a} is off by {error}");
            }
        }
    }

    #[test]
    fn it_can_be_stopped() {
        assert!(
            stretch(&sound(1.0, tone(100.0)), &[(0.0, 0.0), (1.0, 0.9)], 0, RATE, &AtomicBool::new(true)).is_none()
        );
    }
}
