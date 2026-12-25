//! The synthesizer voices. Each call renders one note into a stereo buffer.

use std::f32::consts::TAU;

pub const RATE: u32 = 48_000;
const DT: f32 = 1.0 / RATE as f32;

pub type Buffer = Vec<[f32; 2]>;

#[derive(Clone, Copy, Debug)]
pub enum Voice {
    Kick,
    Snare,
    Clap,
    Hat,
    OpenHat,
    Bass,
    Pluck,
    Lead,
    Pad,
    Stab,
    /// Formant synthesis, for vocal-like hooks.
    Vox,
    /// One stroke of a scratched sample.
    Scratch,
    Bell,
}

pub struct Noise(u32);

impl Noise {
    pub fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(747_796_405) | 1)
    }
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// State-variable filter, returns (low, band, high).
#[derive(Default, Clone, Copy)]
struct Filter {
    a: f32,
    b: f32,
}

impl Filter {
    fn run(&mut self, x: f32, cutoff: f32, q: f32) -> (f32, f32, f32) {
        let g = (std::f32::consts::PI * (cutoff * DT).min(0.45)).tan();
        let k = 1.0 / q;
        let v1 = (self.a + g * (x - self.b)) / (1.0 + g * (g + k));
        let v2 = self.b + g * v1;
        (self.a, self.b) = (2.0 * v1 - self.a, 2.0 * v2 - self.b);
        (v2, v1, x - k * v1 - v2)
    }
}

/// PolyBLEP sawtooth, which removes most of the aliasing.
fn saw(phase: &mut f32, freq: f32) -> f32 {
    let d = freq * DT;
    *phase = (*phase + d).fract();
    let p = *phase;
    let step = if p < d {
        let t = p / d;
        t + t - t * t - 1.0
    } else if p > 1.0 - d {
        let t = (p - 1.0) / d;
        t * t + t + t + 1.0
    } else {
        0.0
    };
    2.0 * p - 1.0 - step
}

pub fn midi(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

/// Adds one note. `at` and `len` are in seconds, `note` is a MIDI pitch.
pub fn play(out: &mut Buffer, voice: Voice, at: f64, len: f32, note: f32, gain: f32, pan: f32, seed: u32) {
    let release = match voice {
        Voice::Pad => 0.35,
        Voice::Lead | Voice::Vox => 0.09,
        Voice::Bell => 0.8,
        Voice::OpenHat | Voice::Clap | Voice::Snare => 0.2,
        _ => 0.05,
    };
    let from = (at * RATE as f64).round().max(0.0) as usize;
    let n = (((len + release) * RATE as f32) as usize).min(out.len().saturating_sub(from));
    let f = midi(note);
    let mut noise = Noise::new(seed + 1);
    let mut phases = [0.0f32, 0.31, 0.62, 0.17, 0.83, 0.47, 0.09];
    let mut filters = [Filter::default(); 5];
    let mut sub = 0.0f32;
    let gains = [(1.0 - pan).min(1.0) * gain, (1.0 + pan).min(1.0) * gain];
    for i in 0..n {
        let t = i as f32 * DT;
        // Linear release, and a 1 ms attack against clicks.
        let gate = (((len + release - t) / release).clamp(0.0, 1.0)) * (t * 1000.0).min(1.0);
        let env = |k: f32| (-t * k).exp();
        let mono = match voice {
            Voice::Kick => {
                sub += (46.0 + 170.0 * env(38.0) + 900.0 * env(300.0)) * DT;
                ((sub * TAU).sin() * env(6.5) * 1.25).tanh() + noise.next() * env(320.0) * 0.12
            }
            Voice::Snare => {
                let (_, band, high) = filters[0].run(noise.next(), 2600.0, 0.8);
                (TAU * 188.0 * t).sin() * env(26.0) * 0.55 + (band * 0.5 + high * 0.5) * env(15.0) * 0.7
            }
            Voice::Clap => {
                // Three short bursts, then a tail.
                let hands: f32 =
                    [0.0, 0.011, 0.023].iter().map(|&o| if t >= o { (-(t - o) * 190.0).exp() } else { 0.0 }).sum();
                let (_, band, _) = filters[0].run(noise.next(), 1500.0, 1.4);
                band * (hands + 0.55 * env(16.0)) * 1.0
            }
            Voice::Hat | Voice::OpenHat => {
                let (_, _, high) = filters[0].run(noise.next(), 7800.0, 0.9);
                high * env(if matches!(voice, Voice::Hat) { 62.0 } else { 11.0 }) * 0.6
            }
            Voice::Bass => {
                let x = saw(&mut phases[0], f) * 0.6 + saw(&mut phases[1], f * 1.004) * 0.4;
                sub += f * DT;
                let (low, ..) = filters[0].run(x, 130.0 + 1500.0 * env(13.0), 1.6);
                (low * 0.8 + (sub * TAU).sin() * 0.75).tanh() * 0.9
            }
            Voice::Pluck => {
                let x = saw(&mut phases[0], f) + 0.6 * saw(&mut phases[1], f * 2.003);
                let (low, ..) = filters[0].run(x, 300.0 + 5200.0 * env(15.0), 1.8);
                low * env(6.0) * 0.6
            }
            Voice::Lead => {
                let vibrato = 1.0 + 0.004 * (TAU * 5.6 * t).sin() * (t * 3.0).min(1.0);
                let x: f32 = [-0.11, -0.05, 0.0, 0.06, 0.12]
                    .iter()
                    .zip(&mut phases)
                    .map(|(d, p)| saw(p, f * vibrato * 2f32.powf(d / 12.0)))
                    .sum();
                let (low, ..) = filters[0].run(x * 0.28, 1400.0 + 3600.0 * env(4.0), 0.9);
                low
            }
            Voice::Pad => {
                let x: f32 =
                    [-0.12, 0.0, 0.10].iter().zip(&mut phases).map(|(d, p)| saw(p, f * 2f32.powf(d / 12.0))).sum();
                let (low, ..) = filters[0].run(x * 0.3, 700.0 + 500.0 * (TAU * 0.21 * (at as f32 + t)).sin(), 0.7);
                low * (t * 9.0).min(1.0)
            }
            Voice::Stab => {
                let x: f32 = [0.0, 3.0, 7.0, 10.0].iter().zip(&mut phases).map(|(d, p)| saw(p, midi(note + d))).sum();
                let (low, ..) = filters[0].run(x * 0.3, 500.0 + 4200.0 * env(11.0), 1.2);
                low * env(5.0) * 1.1
            }
            Voice::Vox => {
                // Sawtooth through three moving formants, from "ya" to "oh". The start varies with the seed.
                let glide = 1.0 - 0.05 * env(28.0) + 0.006 * (TAU * 5.2 * t).sin();
                let buzz = saw(&mut phases[0], f * glide) + 0.08 * noise.next();
                let k = (t * 9.0 + (seed % 3) as f32 * 0.33).min(1.0);
                let mix = |a: f32, b: f32| a + (b - a) * k;
                let formants = [(mix(320.0, 760.0), 1.0), (mix(2200.0, 1180.0), 0.7), (mix(3000.0, 2700.0), 0.35)];
                formants.iter().zip(&mut filters).map(|(&(c, g), fl)| fl.run(buzz, c, 7.0).1 * g).sum::<f32>() * 0.42
            }
            Voice::Scratch => {
                // Pitch follows the speed of the stroke, highest in the middle.
                let u = (t / len.max(0.02)).min(1.0);
                // Rounding can make sin(pi) slightly negative, and powf would return NaN.
                let hand = (std::f32::consts::PI * u).sin().max(0.0);
                let back = if seed.is_multiple_of(2) { 1.0 } else { 0.72 };
                let buzz = saw(&mut phases[0], (60.0 + f * 2.2 * hand) * back) + 0.55 * noise.next();
                let (_, b1, _) = filters[0].run(buzz, (240.0 + 1900.0 * hand) * back, 3.2);
                let (_, b2, _) = filters[1].run(buzz, (900.0 + 3400.0 * hand) * back, 3.0);
                (b1 * 0.75 + b2 * 0.5) * hand.powf(0.6) * 0.85
            }
            Voice::Bell => {
                ((TAU * f * t).sin()
                    + 0.5 * (TAU * f * 3.01 * t).sin() * env(5.0)
                    + 0.25 * (TAU * f * 5.9 * t).sin() * env(13.0))
                    * env(3.2)
                    * 0.42
            }
        };
        let o = &mut out[from + i];
        o[0] += mono * gate * gains[0];
        o[1] += mono * gate * gains[1];
    }
}

/// Ping-pong echo mixed into the buffer.
pub fn echo(buf: &mut Buffer, seconds: f64, feedback: f32, wet: f32) {
    let n = ((seconds * RATE as f64) as usize).max(1);
    let mut line = vec![[0.0f32; 2]; n];
    let mut tone = [0.0f32; 2];
    for (i, s) in buf.iter_mut().enumerate() {
        let old = line[i % n];
        for c in 0..2 {
            tone[c] += (old[1 - c] - tone[c]) * 0.35;
        }
        line[i % n] = [s[0] + tone[0] * feedback, s[1] * 0.4 + tone[1] * feedback];
        s[0] += old[0] * wet;
        s[1] += old[1] * wet;
    }
}

/// Small Schroeder reverb: parallel combs, then allpasses in series.
pub fn room(buf: &mut Buffer, wet: f32) {
    for c in 0..2 {
        let spread = c * 37;
        let mut combs: Vec<(Vec<f32>, f32)> =
            [1687, 1601, 2053, 2251].iter().map(|n| (vec![0.0; n + spread], 0.0)).collect();
        let mut passes: Vec<Vec<f32>> = [347, 113].iter().map(|n| vec![0.0; n + spread]).collect();
        for (i, frame) in buf.iter_mut().enumerate() {
            let x = frame[c];
            let mut y = 0.0;
            for (line, damp) in &mut combs {
                let k = i % line.len();
                *damp += (line[k] - *damp) * 0.55;
                y += line[k];
                line[k] = x + *damp * 0.79;
            }
            y *= 0.25;
            for line in &mut passes {
                let k = i % line.len();
                let old = line[k];
                line[k] = y + old * 0.5;
                y = old - line[k] * 0.5;
            }
            frame[c] = x + y * wet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_is_audible_bounded_and_ends_quietly() {
        use Voice::*;
        for v in [Kick, Snare, Clap, Hat, OpenHat, Bass, Pluck, Lead, Pad, Stab, Vox, Scratch, Bell] {
            let mut b = vec![[0.0; 2]; RATE as usize * 2];
            play(&mut b, v, 0.1, 0.3, 57.0, 1.0, 0.0, 4);
            assert!(b.iter().flatten().all(|x| x.is_finite()), "{v:?} breaks down");
            let peak = b.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.08 && peak < 2.5, "{v:?} peaks at {peak}");
            assert_eq!(b[RATE as usize * 2 - 1], [0.0; 2], "{v:?} never stops");
            assert!(b[..4700].iter().flatten().all(|x| *x == 0.0), "{v:?} starts early");
        }
    }
}
