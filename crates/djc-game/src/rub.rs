//! Moves the platter for the bot, so its scratches are heard.

use djc_audio::AudioEngine;
use djc_core::{Action, CompiledNote, Input, Lane, NoteKind, Phase, ScratchDir, Session};
use std::f64::consts::{PI, TAU};

/// The scratch note being played now, by the player or the bot.
pub fn scratching(s: &Session) -> Option<&CompiledNote> {
    playing(s).map(|i| &s.chart.notes[i])
}

/// The scratch note being played now, but only while its strokes count.
pub fn scoring(s: &Session) -> Option<&CompiledNote> {
    let i = playing(s)?;
    let n = &s.chart.notes[i];
    // Nothing is judged in a free scratch.
    if n.kind.dir().is_none() {
        return Some(n);
    }
    let done = &s.note(i).steps;
    let now = n.steps[1..done.len()].partition_point(|&t| t <= s.time());
    // The stroke before keeps it going until the next one is due.
    (done[now] || (now > 0 && done[now - 1])).then_some(n)
}

/// Lanes that a bot with these inputs ahead of it is about to press.
pub fn arming<'a>(ahead: impl Iterator<Item = &'a Input>, s: &Session) -> [bool; 3] {
    let mut lanes = [false; 3];
    for i in ahead.take_while(|i| i.time < s.time() + 0.1) {
        if let Action::Down(lane) = i.action {
            lanes[lane.index()] = true;
        }
    }
    lanes
}

/// Platter speed of the bot.
pub fn pace(s: &Session) -> f32 {
    scratching(s).map_or(0.0, |n| speed(n, s.time()))
}

fn playing(s: &Session) -> Option<usize> {
    let now = s.time();
    let from = s.chart.notes.partition_point(|n| n.start < now - 20.0);
    // A previous arrow stays active for late input, and the next one can
    // already be armed. Follow the stroke under the needle during that overlap.
    let mut closest = None;
    let mut distance = f64::INFINITY;
    for (i, n) in s.chart.notes[from..].iter().enumerate().take_while(|(_, n)| n.start <= now + 0.1) {
        if !n.kind.scratches() || s.note(from + i).phase != Phase::Active {
            continue;
        }
        if n.start <= now && now < n.end {
            return Some(from + i);
        }
        let gap = (n.start - now).max(now - n.end);
        if gap < distance {
            distance = gap;
            closest = Some(from + i);
        }
    }
    closest
}

/// Speed of a slow scratch.
const DRAG: f64 = 0.45;
/// A pull is a little slower than a push.
const PULL: f64 = 0.8;

/// Seconds of music that a stroke covers.
const STROKE: f64 = 0.15;

/// Speed at a part of a stroke that takes `seconds`: up to speed at once, held, and stopped short of the next one.
fn stroke(part: f64, seconds: f64, share: f64) -> f64 {
    let u = (part / share).clamp(0.0, 1.0);
    let held = (u / 0.24).min((1.0 - u) / 0.26).min(1.0);
    let fast = (STROKE / (seconds * share * 0.78)).clamp(1.1, 2.2);
    fast * (held * PI / 2.0).sin() * (1.12 - 0.24 * u)
}

/// Platter speed of an imitated hand, where 1 is the speed of the song. One stroke per step.
fn speed(n: &CompiledNote, now: f64) -> f32 {
    let dir = match n.kind {
        NoteKind::Scratch { dir, .. } => dir,
        NoteKind::SlowScratch { dir, .. } => {
            let way = if dir == ScratchDir::Down { -1.0 } else { 1.0 };
            // A hand is never quite steady.
            let sway = 0.06 * ((now - n.start) * 1.7 * TAU).sin();
            let grip = ((n.end - now) / 0.06).clamp(0.0, 1.0);
            return (way * (DRAG + sway) * grip) as f32;
        }
        // A free scratch has no steps, so rub back and forth at 4 Hz like the bot.
        _ => {
            let strokes = ((now - n.start) * 8.0).max(0.0);
            let v = stroke(strokes.fract(), 0.125, 0.88);
            return if (strokes as u64).is_multiple_of(2) { v } else { -v * PULL } as f32;
        }
    };
    let step = n.steps.partition_point(|&t| t <= now).clamp(1, n.steps.len() - 1);
    let (from, to) = (n.steps[step - 1], n.steps[step]);
    // Between strokes in the same direction the hand goes back without the record.
    let share = if dir == ScratchDir::Any { 0.88 } else { 0.68 };
    let v = stroke((now - from) / (to - from), to - from, share);
    let back = match dir {
        ScratchDir::Any => step % 2 == 0,
        ScratchDir::Up => false,
        ScratchDir::Down => true,
    };
    if back { (-v * PULL) as f32 } else { v as f32 }
}

#[derive(Default)]
pub struct Rub {
    on: Option<Lane>,
}

impl Rub {
    /// Call every frame. Without a session the record is let go.
    pub fn follow(&mut self, audio: &mut AudioEngine, s: Option<&Session>) {
        let note = s.and_then(|s| Some((scratching(s)?, s.time())));
        let lane = note.map(|n| n.0.lane);
        if let Some(old) = self.on.filter(|_| self.on != lane) {
            audio.scratch(old.index(), None);
        }
        self.on = lane;
        if let Some((n, now)) = note {
            audio.scratch(n.lane.index(), Some(speed(n, now)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, Note, PPQ, Rules, TempoMap, perfect_run};

    #[test]
    fn the_record_goes_back_and_forth_once_for_each_step() {
        let note =
            |dir| Note { tick: 2 * PPQ, lane: Lane::Blue, kind: NoteKind::Scratch { len: PPQ, step: PPQ / 4, dir } };
        // 120 BPM: from 1 s, four strokes of 0.125 s.
        let play = |dir, t: f64| {
            let chart = std::sync::Arc::new(
                Chart { notes: vec![note(dir)], ..Default::default() }
                    .compile(&TempoMap::constant(120.0, 0.0))
                    .unwrap(),
            );
            let mut s = Session::new(chart.clone(), Rules::default());
            perfect_run(&chart).into_iter().filter(|i| i.time <= t).for_each(|i| s.input(i));
            s.advance(t);
            scratching(&s).map(|n| speed(n, t))
        };
        assert_eq!(play(ScratchDir::Any, 0.5), None);
        let strokes = |dir| [1.06, 1.19, 1.31, 1.44].map(|t| play(dir, t).unwrap() > 0.0);
        assert_eq!(strokes(ScratchDir::Any), [true, false, true, false]);
        assert_eq!(strokes(ScratchDir::Up), [true; 4]);
        assert_eq!(strokes(ScratchDir::Down), [false; 4]);
        assert_eq!(play(ScratchDir::Any, 1.7), None);
    }

    #[test]
    fn only_strokes_that_count_are_scoring() {
        let kind = NoteKind::Scratch { len: PPQ, step: PPQ / 4, dir: ScratchDir::Up };
        let chart = Chart { notes: vec![Note { tick: 2 * PPQ, lane: Lane::Blue, kind }], ..Default::default() };
        // 120 BPM: from 1 s, four strokes of 0.125 s.
        let chart = std::sync::Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        let play = |inputs: &[(f64, Action)], t: f64| {
            let mut s = Session::new(chart.clone(), Rules::default());
            inputs.iter().for_each(|&(time, action)| s.input(Input { time, action }));
            s.advance(t);
            (scratching(&s).is_some(), scoring(&s).is_some())
        };
        let down = (1.0, Action::Down(Lane::Blue));
        let (up, back) = ((1.03, Action::Motion(4)), (1.03, Action::Motion(-4)));
        assert_eq!(play(&[down], 1.05), (true, false), "only held");
        assert_eq!(play(&[down, back], 1.05), (true, false), "the wrong way");
        assert_eq!(play(&[up], 1.05), (false, false), "without the button");
        assert_eq!(play(&[down, up], 1.05), (true, true));
        assert_eq!(play(&[down, up], 1.15), (true, true), "the next stroke can still come");
        assert_eq!(play(&[down, up], 1.30), (true, false), "a stroke was left out");
    }

    #[test]
    fn closely_spaced_arrows_drive_the_platter_in_turn() {
        let len = PPQ / 8;
        let notes = (0..5)
            .map(|i| {
                let dir = if i % 2 == 0 { ScratchDir::Up } else { ScratchDir::Down };
                Note { tick: i * len, lane: Lane::Blue, kind: NoteKind::Scratch { len, step: len, dir } }
            })
            .collect();
        let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(135.0, 0.0)).unwrap();
        let mut s = Session::new(chart.into(), Rules::default());
        s.input(Input { time: 0.0, action: Action::Down(Lane::Blue) });
        for i in 0..5 {
            let t = s.chart.notes[i].start + 0.015;
            s.advance(t);
            let v = speed(scratching(&s).unwrap(), t);
            assert!(if i % 2 == 0 { v > 0.0 } else { v < 0.0 }, "stroke {i}: {v}");
        }
    }

    #[test]
    fn a_slow_scratch_is_dragged_steadily_in_its_direction() {
        for (dir, way) in [(ScratchDir::Up, 1.0), (ScratchDir::Down, -1.0)] {
            // 120 BPM: from 1 s to 2 s.
            let kind = NoteKind::SlowScratch { len: 2 * PPQ, dir };
            let notes = vec![Note { tick: 2 * PPQ, lane: Lane::Green, kind }];
            let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
            let chart = std::sync::Arc::new(chart);
            let mut s = Session::new(chart.clone(), Rules::default());
            let mut bot = perfect_run(&chart).into_iter().peekable();
            for i in 0..90 {
                let t = 1.03 + i as f64 * 0.01;
                while let Some(i) = bot.next_if(|i| i.time <= t) {
                    s.input(i);
                }
                s.advance(t);
                let v = speed(scratching(&s).expect("held all the way"), t) * way;
                assert!((0.35..0.55).contains(&v), "{dir:?} at {t}: {v}");
            }
        }
    }
}
