//! Synthesizes the demo songs. Audio and charts come from the same patterns.

mod songs;
pub mod voices;

use crate::autochart::{Cue, Plan, Shape};
use djc_core::{Effect, EffectZone, FaderChange, FaderPos, Lane, PPQ, Span, Tick};
use voices::{Buffer, RATE, Voice, echo, play, room};

pub use songs::all;

/// Sixteenth steps, 16 or 32 of them: `X` accent, `x` normal, `o` soft, `-` holds the note before it, `.` rest. In red
/// patterns `s` is a scratch stroke and `f` a free scratch. Those go to whichever song the crossfader has open, as red
/// cannot be scratched.
type Pattern = &'static str;

/// A part of a song. Patterns repeat every two bars.
#[derive(Clone, Copy)]
pub struct Section {
    pub bars: i32,
    pub drums: Drums,
    pub bass: Pattern,
    pub green: Pattern,
    pub red: Pattern,
    pub blue: Pattern,
    /// Replaces the last two bars of the red pattern.
    pub fill: Pattern,
    /// Crossfader: `L`, `C` or `R` per half bar, repeated over the section.
    pub fader: &'static str,
    pub effects: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Drums {
    None,
    Light,
    Full,
}

pub struct Tune {
    pub id: &'static str,
    /// (title, artist) of both tracks.
    pub tracks: [(&'static str, &'static str); 2],
    pub genre: &'static str,
    pub bpm: f64,
    /// Root notes of a four-bar chord progression, as MIDI pitches.
    pub roots: [f32; 4],
    /// Scale in semitones.
    pub scale: [f32; 7],
    pub kick: Pattern,
    pub snare: Pattern,
    pub hat: Pattern,
    pub green_voice: Voice,
    pub blue_voice: Voice,
    /// Melodies in scale degrees. Every note takes the next one.
    pub green_tune: &'static [i32],
    pub blue_tune: &'static [i32],
    pub swing: f64,
    /// Effects of the two zones.
    pub effects: [Effect; 2],
    pub sections: &'static [Section],
}

pub struct Rendered {
    /// Green, red, blue, backing.
    pub stems: [Buffer; 4],
    pub plan: Plan,
}

const STEP: Tick = PPQ / 4;

impl Tune {
    pub fn bars(&self) -> i32 {
        self.sections.iter().map(|s| s.bars).sum()
    }

    fn seconds(&self, tick: f64) -> f64 {
        tick / PPQ as f64 * 60.0 / self.bpm
    }

    /// Time of a sixteenth step in seconds, including swing.
    fn step_time(&self, step: i32) -> f64 {
        self.seconds(step as f64 * STEP as f64 + if step % 2 == 1 { self.swing * STEP as f64 } else { 0.0 })
    }

    /// Pitch of a scale degree above the root of the bar's chord.
    fn pitch(&self, bar: i32, degree: i32) -> f32 {
        self.roots[bar.rem_euclid(4) as usize]
            + self.scale[degree.rem_euclid(7) as usize]
            + 12.0 * degree.div_euclid(7) as f32
    }

    pub fn render(&self) -> Rendered {
        let total = self.seconds((self.bars() * 4 * PPQ) as f64) + 3.0;
        let mut stems: [Buffer; 4] = std::array::from_fn(|_| vec![[0.0; 2]; (total * RATE as f64) as usize]);
        let mut plan = Plan { bars: self.bars(), ..Default::default() };
        let mut start = 0;
        let mut counts = [0usize; 3];
        for s in self.sections {
            self.backing(&mut stems[3], s, start);
            for lane in Lane::ALL {
                self.lane(&mut stems[lane.index()], &mut plan.cues, s, start, lane, &mut counts[lane.index()]);
            }
            self.fader(&mut plan.fades, s, start);
            if s.effects {
                // Two effect zones with a bar of rest after each.
                for half in 0..2 {
                    let span = Span { tick: (start + half * s.bars / 2) * 4 * PPQ, len: (s.bars / 2 - 1) * 4 * PPQ };
                    plan.effects.push(EffectZone { span, lane: None, effect: self.effects[half as usize] });
                }
            }
            start += s.bars;
        }
        let beat = 60.0 / self.bpm;
        echo(&mut stems[0], beat * 0.75, 0.42, 0.26);
        echo(&mut stems[2], beat * 0.75, 0.36, 0.22);
        for (stem, wet) in stems.iter_mut().zip([0.24, 0.16, 0.30, 0.05]) {
            room(stem, wet);
        }
        self.master(&mut stems);
        Rendered { stems, plan }
    }

    fn fader(&self, out: &mut Vec<(FaderChange, f32)>, s: &Section, bar: i32) {
        let moves: Vec<char> = s.fader.chars().collect();
        for i in 0..s.bars * 2 {
            let pos = match moves[i as usize % moves.len()] {
                'L' => FaderPos::Left,
                'R' => FaderPos::Right,
                _ => FaderPos::Center,
            };
            if out.last().map_or(FaderPos::Center, |l| l.0.pos) != pos {
                // Weight by position: section start, bar pair, bar, half bar.
                let weight = if i == 0 {
                    1.0
                } else if i % 4 == 0 {
                    0.8
                } else if i % 2 == 0 {
                    0.6
                } else {
                    0.3
                };
                out.push((FaderChange { tick: (bar * 8 + i * 4) * STEP * 2, pos }, weight));
            }
        }
    }

    fn backing(&self, out: &mut Buffer, s: &Section, bar: i32) {
        let root_step = bar * 16;
        for i in 0..s.bars * 16 {
            let step = root_step + i;
            let at = self.step_time(step);
            let here = i as usize % 32;
            let last_bar = i >= (s.bars - 1) * 16;
            let hit = |p: Pattern| match p.as_bytes().get(here % p.len().max(1)) {
                Some(b'X') => 1.0,
                Some(b'x') => 0.8,
                Some(b'o') => 0.45,
                _ => 0.0,
            };
            let seed = step as u32 * 7;
            if s.drums == Drums::Full {
                if hit(self.kick) > 0.0 {
                    play(out, Voice::Kick, at, 0.32, 0.0, 0.95 * hit(self.kick), 0.0, seed);
                }
                // Snare roll into the next part.
                let roll = last_bar && i % 16 >= 12;
                if hit(self.snare) > 0.0 || roll {
                    let g = hit(self.snare).max(if roll { 0.35 + 0.12 * (i % 4) as f32 } else { 0.0 });
                    play(out, Voice::Snare, at, 0.16, 0.0, 0.62 * g, 0.0, seed + 1);
                    play(out, Voice::Clap, at, 0.12, 0.0, 0.42 * g, 0.12, seed + 2);
                }
            }
            if s.drums != Drums::None && hit(self.hat) > 0.0 {
                let open = here % 4 == 2 && s.drums == Drums::Full;
                play(
                    out,
                    if open { Voice::OpenHat } else { Voice::Hat },
                    at,
                    if open { 0.14 } else { 0.05 },
                    0.0,
                    0.34 * hit(self.hat),
                    if i % 4 == 0 { -0.2 } else { 0.25 },
                    seed + 3,
                );
            }
            if hit(s.bass) > 0.0 {
                let len = self.seconds((1 + self.sustain(s.bass, here)) as f64 * STEP as f64) as f32 * 0.92;
                let octave = if here % 16 == 14 { 12.0 } else { 0.0 };
                play(
                    out,
                    Voice::Bass,
                    at,
                    len,
                    self.pitch(bar + i / 16, 0) - 12.0 + octave,
                    0.52 * hit(s.bass),
                    0.0,
                    seed + 4,
                );
            }
        }
        for b in 0..s.bars {
            let at = self.step_time((bar + b) * 16);
            let len = self.seconds(4.0 * PPQ as f64) as f32;
            for (d, pan) in [(0, -0.4), (2, 0.4), (4, 0.0)] {
                play(out, Voice::Pad, at, len, self.pitch(bar + b, d) + 12.0, 0.13, pan, (bar + b) as u32);
            }
        }
        if bar > 0 {
            // Crash at the start of every part but the first.
            play(out, Voice::OpenHat, self.step_time(root_step), 1.4, 0.0, 0.5, 0.0, 99);
        }
    }

    /// Number of steps the note at `i` is held after its own.
    fn sustain(&self, p: Pattern, i: usize) -> i32 {
        p.bytes().skip(i % p.len() + 1).take_while(|b| *b == b'-').count() as i32
    }

    /// The song used for a scratch that starts at step `i` of a section.
    fn scratched(&self, s: &Section, i: i32) -> Lane {
        match s.fader.as_bytes()[(i / 8) as usize % s.fader.len()] {
            b'L' => Lane::Green,
            b'R' => Lane::Blue,
            _ if i / 32 % 2 == 0 => Lane::Green,
            _ => Lane::Blue,
        }
    }

    fn lane(&self, out: &mut Buffer, cues: &mut Vec<Cue>, s: &Section, bar: i32, lane: Lane, count: &mut usize) {
        for i in 0..s.bars * 16 {
            let red = if !s.fill.is_empty() && i >= (s.bars - 2) * 16 { s.fill } else { s.red };
            // Start step of the scratch in progress, if any.
            let scratch = {
                let b = red.as_bytes();
                let here = i as usize % 32 % b.len().max(1);
                let part = |c: u8| matches!(c, b's' | b'f' | b'-');
                let run = (0..=here).rev().take_while(|&k| b.get(k).is_some_and(|&c| part(c))).last();
                run.filter(|&k| b[k] != b'-').map(|k| i - (here - k) as i32)
            };
            let p = match scratch {
                Some(from) if lane == self.scratched(s, from) => red,
                Some(_) if lane == Lane::Red => continue,
                _ => [s.green, red, s.blue][lane.index()],
            };
            if p.is_empty() {
                continue;
            }
            let here = i as usize % 32 % p.len();
            let c = p.as_bytes()[here];
            let strength = match c {
                b'X' => 0.92,
                b'x' => 0.6,
                b'o' => 0.3,
                b's' | b'f' => 1.0,
                _ => continue,
            };
            // Later strokes belong to the first cue of a scratch.
            let run = |b: u8| p.bytes().skip(here).take_while(|x| *x == b || (*x == b'-' && b == b's')).count() as i32;
            let first = here == 0 || !(p.as_bytes()[here - 1] == c || (c == b's' && p.as_bytes()[here - 1] == b'-'));
            let step = bar * 16 + i;
            let (tick, at, chord) = (step * STEP, self.step_time(step), bar + i / 16);
            let seed = step as u32 * 3 + lane.index() as u32;
            let held = self.sustain(p, here);
            let len = self.seconds((1 + held) as f64 * STEP as f64) as f32;
            match c {
                b's' => {
                    play(out, Voice::Scratch, at, len * 0.96, 60.0, 0.62, 0.0, seed);
                    if first {
                        cues.push(Cue {
                            tick,
                            lane,
                            strength,
                            shape: Shape::Scratch(run(b's') * STEP, (1 + held) * STEP),
                        });
                    }
                    continue;
                }
                b'f' => {
                    if first {
                        cues.push(Cue { tick, lane, strength, shape: Shape::Free(run(b'f') * STEP) });
                    }
                    // A vocal note for the player to scratch.
                    if first {
                        let len = self.seconds((run(b'f') * STEP) as f64) as f32;
                        play(out, Voice::Vox, at, len, self.pitch(chord, 0) + 12.0, 0.5, 0.0, seed);
                    }
                    continue;
                }
                _ => {}
            }
            let (voice, tune, gain, pan) = match lane {
                Lane::Green => (self.green_voice, self.green_tune, 0.50, -0.22),
                Lane::Blue => (self.blue_voice, self.blue_tune, 0.50, 0.22),
                Lane::Red => (Voice::Stab, &[0][..], 0.46, 0.0),
            };
            let degree = tune[*count % tune.len()];
            *count += 1;
            play(
                out,
                voice,
                at,
                len * if held > 0 { 0.98 } else { 0.85 },
                self.pitch(chord, degree) + 12.0,
                gain * (0.55 + 0.45 * strength),
                pan,
                seed,
            );
            // Quarter notes count as stronger than those in between.
            let place = if step % 4 == 0 {
                0.08
            } else if step % 2 == 0 {
                0.0
            } else {
                -0.12
            };
            let shape = if held >= 7 { Shape::Hold((held + 1) * STEP - STEP / 2) } else { Shape::Hit };
            cues.push(Cue { tick, lane, strength: (strength + place).clamp(0.05, 0.98), shape });
        }
    }

    /// Normalizes the loudness of the full mix and limits it, with the same gain for every stem.
    fn master(&self, stems: &mut [Buffer; 4]) {
        let n = stems[0].len();
        let sum = |i: usize, c: usize| stems.iter().map(|s| s[i][c]).sum::<f32>();
        let mut loud = 0.0f64;
        for i in (0..n).step_by(3) {
            loud += (sum(i, 0) as f64).powi(2);
        }
        let rms = (loud / (n / 3) as f64).sqrt() as f32;
        let gain = 0.17 / rms.max(1e-4);
        // One limiter for all stems keeps their balance.
        let ahead = RATE as usize / 400;
        let peaks: Vec<f32> = (0..n).map(|i| sum(i, 0).abs().max(sum(i, 1).abs()) * gain).collect();
        let mut hold = (0.89 / peaks[..ahead].iter().copied().fold(0.89f32, f32::max)).min(1.0);
        for i in 0..n {
            let peak = peaks[i..(i + ahead).min(n)].iter().step_by(4).fold(0.0f32, |m, p| m.max(*p));
            let want = (0.89 / peak.max(0.89)).min(1.0);
            hold += (want - hold) * if want < hold { 0.05 } else { 0.00012 };
            for s in stems.iter_mut() {
                s[i][0] *= gain * hold;
                s[i][1] *= gain * hold;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autochart;
    use djc_core::{Difficulty, NoteKind};

    #[test]
    fn songs_render_cleanly_and_chart_at_every_difficulty() {
        for t in all() {
            for s in t.sections {
                for p in [s.green, s.red, s.blue, s.fill, s.bass, t.kick, t.snare, t.hat] {
                    assert!([0, 16, 32].contains(&p.len()), "{}: pattern of {} steps", t.id, p.len());
                }
                assert!(s.fader.chars().all(|c| "LCR".contains(c)) && !s.fader.is_empty());
            }
            let r = t.render();
            for i in 0..r.stems[0].len() {
                for c in 0..2 {
                    let v: f32 = r.stems.iter().map(|s| s[i][c]).sum();
                    assert!(v.abs() <= 1.1, "{} clips: {v} at {i}", t.id);
                }
            }
            let mut last = 0;
            for d in Difficulty::ALL {
                let c = autochart::build(&r.plan, d);
                c.validate().unwrap();
                assert!(c.notes.len() > last, "{} {d:?}: {}", t.id, c.notes.len());
                let scratches: Vec<Lane> = c
                    .notes
                    .iter()
                    .filter(|n| matches!(n.kind, NoteKind::Scratch { .. } | NoteKind::FreeScratch { .. }))
                    .map(|n| n.lane)
                    .collect();
                assert!(!scratches.contains(&Lane::Red));
                assert!(
                    d != Difficulty::Expert || scratches.contains(&Lane::Green) || scratches.contains(&Lane::Blue),
                    "{}: nothing to scratch",
                    t.id
                );
                last = c.notes.len();
            }
        }
    }
}
