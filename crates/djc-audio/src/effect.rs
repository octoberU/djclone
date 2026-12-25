//! The effects of the dial. Runs on the audio thread, so nothing allocates after [`Rack::new`].

use crate::filter::Svf;
use crate::mixer::{Ramp, STEM_COUNT};
use djc_core::Effect;
use std::f32::consts::TAU;

type Stereo = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectSetup {
    pub effect: Effect,
    /// The stems that go through it.
    pub stems: [bool; STEM_COUNT],
    /// Song time of any beat, and the length of a beat. Seconds.
    pub grid: f64,
    pub beat: f64,
}

/// Delay line, in frames. A power of two, about 11 s at 48 kHz.
const MEMORY: usize = 1 << 19;
/// Dial amount at which a roll starts.
const CATCH: f32 = 0.08;
/// Seconds that echoes ring on after their zone.
const TAIL: f32 = 3.0;

pub(crate) struct Rack {
    now: Option<EffectSetup>,
    /// Takes over once the current effect has faded out.
    next: Option<Option<EffectSetup>>,
    on: Ramp,
    amount: Ramp,
    memory: Box<[Stereo]>,
    head: usize,
    /// Frames written to `memory` since this effect started.
    heard: usize,
    svf: Svf,
    phase: f32,
    /// Bit reduction: the sample being held.
    held: Stereo,
    /// Bit reduction: frames since the last sample. Robot, delay: period in frames.
    count: f32,
    /// Stutter: gate. Delay: echo level.
    level: f32,
    /// Song time where the loop of a roll starts.
    roll: Option<f64>,
    tail: f32,
}

impl Rack {
    pub fn new() -> Self {
        Self {
            now: None,
            next: None,
            on: Ramp::new(0.0),
            amount: Ramp::new(0.0),
            memory: vec![[0.0; 2]; MEMORY].into_boxed_slice(),
            head: 0,
            heard: 0,
            svf: Svf::new(),
            phase: 0.0,
            held: [0.0; 2],
            count: 0.0,
            level: 1.0,
            roll: None,
            tail: 0.0,
        }
    }

    pub fn set(&mut self, setup: Option<EffectSetup>) {
        self.next = Some(setup);
        self.amount.target = 0.0;
        // Echoes ring on after a zone, unless another one follows directly.
        self.tail = if setup.is_none() && self.now.is_some_and(|n| n.effect == Effect::Delay) { TAIL } else { 0.0 };
    }

    /// Call when the song jumps, so that nothing from before is repeated.
    pub fn jump(&mut self) {
        (self.heard, self.roll) = (0, None);
    }

    pub fn turn(&mut self, amount: f32) {
        self.amount.target = amount.clamp(-1.0, 1.0);
    }

    fn start(&mut self, setup: Option<EffectSetup>) {
        self.now = setup;
        self.on = Ramp { now: 0.0, target: 1.0 };
        self.amount.now = 0.0;
        (self.heard, self.svf, self.phase, self.held, self.count, self.level, self.roll) =
            (0, Svf::new(), 0.0, [0.0; 2], 0.0, 1.0, None);
    }

    /// The stems that go through [`Self::run`].
    #[inline]
    pub fn stems(&self) -> Option<[bool; STEM_COUNT]> {
        self.now.map(|n| n.stems)
    }

    /// Call for every frame, also without an effect.
    #[inline]
    pub fn tick(&mut self, rate: f32) {
        if self.next.is_some() {
            self.on.target = 0.0;
            self.tail = (self.tail - 1.0 / rate).max(0.0);
            if self.now.is_none() || (self.on.now <= 0.0 && self.tail <= 0.0) {
                let setup = self.next.take().flatten();
                let amount = self.amount.target;
                self.start(setup);
                self.amount.target = amount;
            }
        }
        self.on.tick(100.0 / rate);
        self.amount.tick(25.0 / rate);
    }

    /// Reads the delay line, with linear interpolation.
    #[inline]
    fn ago(&self, frames: f32) -> Stereo {
        let whole = frames as usize;
        if whole + 1 >= self.heard.min(MEMORY) {
            return [0.0; 2];
        }
        let f = frames - whole as f32;
        let at = |n: usize| self.memory[(self.head + MEMORY - n) & (MEMORY - 1)];
        let (a, b) = (at(whole), at(whole + 1));
        std::array::from_fn(|c| a[c] + (b[c] - a[c]) * f)
    }

    #[inline]
    fn remember(&mut self, x: Stereo) {
        self.memory[self.head] = x;
        self.head = (self.head + 1) & (MEMORY - 1);
        self.heard += 1;
    }

    /// Processes one frame. `pos` is the song time.
    #[inline]
    pub fn run(&mut self, x: Stereo, pos: f64, rate: f32) -> Stereo {
        let Some(setup) = self.now else { return x };
        let (a, on) = (self.amount.now, self.on.now);
        let k = a.abs();
        let blend =
            |from: Stereo, to: Stereo, m: f32| -> Stereo { std::array::from_fn(|c| from[c] + (to[c] - from[c]) * m) };
        // Effects fade in over the first part of the dial, so nothing is heard at 0.
        let most = |times: f32| (k * times).min(1.0);
        let wet = match setup.effect {
            Effect::Filter => self.svf.sweep(x, a, rate),
            Effect::BeatRoll | Effect::BeatRollAdvance => {
                self.remember(x);
                self.repeat(x, k, pos, rate, &setup)
            }
            Effect::Stutter => {
                let part = setup.beat * [0.5, 0.25, 0.125, 0.0625][(k * 3.99) as usize];
                let open = ((pos - setup.grid) / part).rem_euclid(1.0) < 0.5;
                let want = if open { 1.0 } else { 1.0 - most(4.0) };
                self.level += (want - self.level) * (700.0 / rate).min(1.0);
                x.map(|v| v * self.level)
            }
            Effect::Delay => {
                // 3/4 beat to the right, 1/2 beat to the left. Only changes near 0, where no echo is heard.
                if self.count == 0.0 || k < 0.04 {
                    self.count = (setup.beat * if a < 0.0 { 0.5 } else { 0.75 }) as f32 * rate;
                }
                let echo = self.ago((self.count - 1.0).clamp(1.0, MEMORY as f32 / 2.0));
                let back = 0.35 + 0.35 * k;
                self.remember(std::array::from_fn(|c| x[c] * on + echo[c] * back));
                // Frozen once the zone has ended, while the echoes ring on.
                if on >= 1.0 {
                    self.level = most(1.2);
                }
                let fade = if self.next.is_some() { (self.tail / 0.5).min(1.0) } else { 1.0 };
                return std::array::from_fn(|c| x[c] + echo[c] * self.level * 0.9 * fade);
            }
            Effect::Flanger => {
                self.phase = (self.phase + 0.35 / rate).fract();
                let sweep = 0.5 - 0.5 * (self.phase * TAU).cos();
                let comb = self.ago((0.0004 + 0.0055 * k * sweep) * rate);
                self.remember(std::array::from_fn(|c| x[c] + comb[c] * 0.6 * most(2.0)));
                blend(x, std::array::from_fn(|c| (x[c] - comb[c]) * 0.75), most(3.0))
            }
            Effect::Wah => {
                let hz = 380.0 * 7.0f32.powf((a + 1.0) / 2.0);
                let band = self.svf.band(x, hz, rate);
                blend(x, std::array::from_fn(|c| band[c] * 2.2 + x[c] * 0.15), most(4.0))
            }
            Effect::RingMod => {
                self.phase = (self.phase + 35.0 * 40.0f32.powf(k) / rate).fract();
                let tone = (self.phase * TAU).sin() * 1.3;
                blend(x, x.map(|v| v * tone), most(3.0))
            }
            Effect::Robot => {
                // Comb filter, tuned from C2 (65.4 Hz) up two octaves in semitones.
                let period = rate / (65.4 * 2f32.powf((k * 24.0).round() / 12.0));
                self.count =
                    if self.count == 0.0 { period } else { self.count + (period - self.count) * (200.0 / rate) };
                let ring = self.ago(self.count);
                self.remember(std::array::from_fn(|c| x[c] * 0.4 + ring[c] * 0.9));
                blend(x, ring.map(|v| v * 1.1), most(3.0) * 0.9)
            }
            Effect::BitReduction => {
                self.count += 1.0;
                if self.count >= 1.0 + k * k * 36.0 {
                    self.count = 0.0;
                    let levels = 2f32.powf(11.0 - 8.0 * k);
                    self.held = x.map(|v| (v * levels).round() / levels);
                }
                blend(x, self.held, most(8.0))
            }
        };
        blend(x, wet, on)
    }

    fn repeat(&mut self, x: Stereo, k: f32, pos: f64, rate: f32, setup: &EffectSetup) -> Stereo {
        if k < CATCH {
            self.roll = None;
            return x;
        }
        let moves_on = setup.effect == Effect::BeatRollAdvance;
        let notch = ((k - CATCH) / (1.0 - CATCH) * 3.99) as usize;
        let part = setup.beat * if moves_on { [0.5, 0.25, 0.125, 0.0625] } else { [1.0, 0.5, 0.25, 0.125] }[notch];
        // Take a new loop after a bar, or after a beat for the rolling kind.
        let limit = setup.beat * if moves_on { 1.0 } else { 4.0 };
        let from = match self.roll {
            Some(r) if (r..r + limit).contains(&pos) => r,
            _ => setup.grid + ((pos - setup.grid) / part).floor() * part,
        };
        self.roll = Some(from);
        let round = ((pos - from) / part).floor();
        let back = (round * part * rate as f64).round() as usize;
        // `head` is the next frame to write.
        if back == 0 || back + 1 >= self.heard.min(MEMORY) {
            return x;
        }
        let y = self.memory[(self.head + MEMORY - 1 - back) & (MEMORY - 1)];
        // 100 frame fades at the ends of the loop.
        let into = (pos - from - round * part) as f32 * rate;
        let edge = (into.min(part as f32 * rate - into) / 100.0).clamp(0.0, 1.0);
        y.map(|v| v * edge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn setup(effect: Effect) -> EffectSetup {
        EffectSetup { effect, stems: [true; 4], grid: 0.0, beat: 0.5 }
    }

    /// Test signal: two tones and pulsed noise, about as loud as music.
    fn song(i: usize) -> Stereo {
        let t = i as f32 / RATE;
        let noise = ((i as u32).wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5;
        let v =
            0.25 * (t * 110.0 * TAU).sin() + 0.15 * (t * 1870.0 * TAU).sin() + 0.1 * noise * (1.0 - (t * 4.0).fract());
        [v, -v]
    }

    /// Plays from 0 s with the dial at `dial(t)`. The zone lasts until `end`.
    fn play(effect: Effect, seconds: f32, end: f32, dial: impl Fn(f32) -> f32) -> Vec<Stereo> {
        let mut r = Rack::new();
        r.set(Some(setup(effect)));
        let mut ended = false;
        (0..(seconds * RATE) as usize)
            .map(|i| {
                let t = i as f32 / RATE;
                if t >= end && !ended {
                    ended = true;
                    r.set(None);
                } else if !ended {
                    r.turn(dial(t));
                }
                r.tick(RATE);
                r.run(song(i), t as f64, RATE)
            })
            .collect()
    }

    fn loud(v: &[Stereo]) -> f32 {
        (v.iter().map(|s| s[0] * s[0]).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn a_dial_at_rest_leaves_the_song_alone() {
        for e in Effect::ALL {
            let out = play(e, 1.0, 9.0, |_| 0.0);
            assert!(out.iter().enumerate().all(|(i, s)| (s[0] - song(i)[0]).abs() < 1e-4), "{e:?}");
        }
    }

    #[test]
    fn every_effect_is_heard_stays_in_bounds_and_goes_away() {
        for e in Effect::ALL {
            let clean = loud(&(0..48_000).map(song).collect::<Vec<_>>());
            for dial in [-1.0, -0.4, 0.4, 1.0] {
                let out = play(e, 6.0, 2.0, |_| dial);
                assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() < 1.6), "{e:?} at {dial}");
                let mid = &out[48_000..90_000];
                let change = mid.iter().enumerate().map(|(i, s)| [s[0] - song(i + 48_000)[0]; 2]).collect::<Vec<_>>();
                assert!(loud(&change) > clean * 0.15, "{e:?} at {dial}: {}", loud(&change));
                // The filter may take nearly everything away.
                assert!(
                    (0.08..2.2).contains(&(loud(mid) / clean)),
                    "{e:?} at {dial}: {} times as loud",
                    loud(mid) / clean
                );
                let after = 48_000 * 5 + 5000;
                assert!(
                    out[after..].iter().enumerate().all(|(i, s)| (s[0] - song(i + after)[0]).abs() < 1e-4),
                    "{e:?} rings on"
                );
            }
            // Turning fast must stay in bounds.
            let out = play(e, 2.0, 9.0, |t| (t * 9.0).sin());
            assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() < 1.6), "{e:?}");
        }
    }

    #[test]
    fn a_roll_repeats_the_same_piece_of_the_beat() {
        // Turned a little at 1.0 s, on a beat: loops of a whole beat, 0.5 s.
        let out = play(Effect::BeatRoll, 2.6, 9.0, |t| if t < 1.0 { 0.0 } else { 0.15 });
        for i in [500, 9_000, 20_000] {
            for round in 1..3 {
                assert!(
                    (out[48_000 + round * 24_000 + i][0] - song(48_000 + i)[0]).abs() < 1e-3,
                    "round {round} at {i}"
                );
            }
        }
        // The other kind has moved on by then.
        let out = play(Effect::BeatRollAdvance, 2.6, 9.0, |t| if t < 1.0 { 0.0 } else { 0.15 });
        assert!((out[48_000 + 24_000 + 12_000 + 5_000][0] - song(48_000 + 24_000 + 5_000)[0]).abs() < 1e-3);
    }

    #[test]
    fn echoes_ring_on_after_the_zone_but_not_forever() {
        // A single click at 1.4 s, just before the zone ends.
        let mut r = Rack::new();
        r.set(Some(setup(Effect::Delay)));
        let out: Vec<f32> = (0..48_000 * 6)
            .map(|i| {
                if i < 72_000 {
                    r.turn(0.9);
                } else if i == 72_000 {
                    r.set(None);
                }
                r.tick(RATE);
                r.run([(i == 67_200) as u8 as f32; 2], i as f64 / 48_000.0, RATE)[0]
            })
            .collect();
        let echo = 67_200 + 18_000;
        let near = |at: usize| out[at - 3..at + 3].iter().copied().fold(0.0, f32::max);
        assert!(
            near(echo) > 0.5 && near(echo + 18_000) > 0.2 && near(echo + 18_000) < near(echo),
            "{} {}",
            near(echo),
            near(echo + 18_000)
        );
        assert!(out[48_000 * 5..].iter().all(|v| *v == 0.0));
    }
}
