//! Generates a flawless run, for the demo, star thresholds and tests.

use crate::chart::{Compiled, CompiledFade, CompiledNote, CompiledSpike, NoteKind, ScratchDir};
use crate::engine::{Action, Input};

/// Seconds between movements of the platter or the dial.
const REPORT: f64 = 0.025;
/// Seconds until the stroke for an arrow.
const ARROW: f64 = 0.02;

pub fn perfect_run(chart: &Compiled) -> Vec<Input> {
    run(chart, |_| Some(0.0))
}

/// Something a bot can get right or wrong.
#[derive(Clone, Copy, Debug)]
pub enum Task<'a> {
    Note(&'a CompiledNote),
    Fade(&'a CompiledFade),
    Spike(&'a CompiledSpike),
}

/// A run in which `play` decides about each note and crossfade: how many seconds late it is, or `None` to leave it out.
pub fn run(chart: &Compiled, mut play: impl FnMut(Task) -> Option<f64>) -> Vec<Input> {
    let mut out: Vec<Input> = vec![];
    let moves: Vec<_> = chart.fader.iter().filter(|f| !f.joined).collect();
    for (i, f) in moves.iter().enumerate() {
        let late = play(Task::Fade(f)).unwrap_or(0.45);
        let next = moves.get(i + 1).map_or(f64::INFINITY, |n| n.time);
        out.push(Input { time: (f.time + late).min((f.time + next) / 2.0), action: Action::Fader(f.pos) });
    }
    for (i, s) in chart.spikes.iter().enumerate() {
        let Some(late) = play(Task::Spike(s)) else { continue };
        let fader = |time, pos| Input { time, action: Action::Fader(pos) };
        out.push(fader(s.time + late, s.pos));
        // The next move takes it away from there.
        let ends = |t: f64| (t - s.until).abs() < 1e-6;
        if !chart.spikes.get(i + 1).is_some_and(|n| ends(n.time)) && !moves.iter().any(|f| ends(f.time)) {
            out.push(fader(s.until + late, s.from));
        }
    }
    let mut platter = 1;
    for (i, n) in chart.notes.iter().enumerate() {
        if n.kind.is_free() {
            let Some(late) = play(Task::Note(n)) else { continue };
            for (k, &tap) in n.steps.iter().enumerate().filter(|(_, tap)| **tap >= n.start + late) {
                let next = n.steps.get(k + 1).copied().unwrap_or(n.end);
                out.push(Input { time: tap, action: Action::Down(n.lane) });
                out.push(Input { time: tap + (next - tap).min(0.12) * 0.7, action: Action::Up(n.lane) });
            }
            continue;
        }
        let Some(late) = play(Task::Note(n)) else { continue };
        let next = chart.notes[i + 1..].iter().find(|m| m.lane == n.lane).map_or(f64::INFINITY, |m| m.start);
        let scratch = n.kind.dir().is_some();
        let up = match n.kind {
            NoteKind::Tap => n.start + 0.06,
            _ => n.end,
        };
        // Let go before the next note on this lane.
        // Leave room after the last stroke, even on a long sequence followed
        // immediately by a new direction.
        let last = if scratch { n.steps[n.steps.len() - 2] } else { n.start };
        let up = up.min(last + (next - last) * 0.9);
        out.push(Input { time: n.start + late, action: Action::Down(n.lane) });
        if let NoteKind::Scratch { dir, .. } = n.kind {
            for w in n.steps.windows(2) {
                platter = match dir {
                    ScratchDir::Any => -platter,
                    ScratchDir::Up => 1,
                    ScratchDir::Down => -1,
                };
                // An arrow wants its stroke right away.
                let long = if dir == ScratchDir::Any { f64::INFINITY } else { ARROW };
                let time = w[0] + ((w[1] - w[0]) * 0.25).min(long);
                out.push(Input { time, action: Action::Motion(platter * 4) });
            }
        }
        if let NoteKind::SlowScratch { dir, .. } = n.kind {
            let reports = ((up - n.start) / REPORT) as usize;
            let way = if dir == ScratchDir::Down { -1 } else { 1 };
            out.extend(
                (0..reports).map(|k| Input { time: n.start + (k as f64 + 0.5) * REPORT, action: Action::Motion(way) }),
            );
        }
        if matches!(n.kind, NoteKind::FreeScratch { .. }) {
            // Nothing is judged here. Back and forth every eighth of a second.
            let reports = ((up - n.start) / REPORT) as usize;
            out.extend((1..reports).map(|k| Input {
                time: n.start + k as f64 * REPORT,
                action: Action::Motion(if k / 5 % 2 == 0 { 4 } else { -4 }),
            }));
        }
        out.push(Input { time: up.max(n.start + late + 0.01), action: Action::Up(n.lane) });
    }
    for e in &chart.effects {
        // Back and forth, 1.5 s per cycle.
        let reports = ((e.end - e.start) / REPORT) as usize;
        out.extend((0..reports).map(|k| {
            let t = k as f64 * REPORT;
            Input { time: e.start + t, action: Action::Dial(0.34 * (t / 1.5 * std::f64::consts::TAU).sin() as f32) }
        }));
    }
    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}
