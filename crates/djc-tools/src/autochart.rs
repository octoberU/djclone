//! Generates charts from musical events, one per difficulty.

use djc_core::{
    Chart, Difficulty, EffectZone, FaderChange, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Span, Tick,
};

/// A musical event that can become a note.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub tick: Tick,
    pub lane: Lane,
    /// 0 to 1. Easier charts only keep the stronger ones.
    pub strength: f32,
    pub shape: Shape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Hit,
    Hold(Tick),
    /// Length and length per stroke. Green and blue only, as red cannot be scratched.
    Scratch(Tick, Tick),
    Free(Tick),
}

impl Shape {
    fn len(self) -> Tick {
        match self {
            Shape::Hit => 0,
            Shape::Hold(l) | Shape::Scratch(l, _) | Shape::Free(l) => l,
        }
    }
}

/// Input for [`build`].
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub cues: Vec<Cue>,
    /// Crossfader moves and their weight, 0 to 1.
    pub fades: Vec<(FaderChange, f32)>,
    pub effects: Vec<EffectZone>,
    pub bars: i32,
    /// Delay of every second sixteenth, in ticks.
    pub swing: Tick,
}

const SIXTEENTH: Tick = PPQ / 4;

struct Limits {
    grid: Tick,
    /// Minimum distance between notes at different ticks.
    gap: Tick,
    /// Maximum number of notes on the same tick.
    together: usize,
    weakest: f32,
    weakest_fade: f32,
    /// Distance to keep from a crossfade.
    fade_room: Tick,
    scratch_step: Tick,
}

fn limits(d: Difficulty) -> Limits {
    let (grid, gap, together, weakest, weakest_fade, fade_room, scratch_step) = match d {
        // No crossfades on Easy, as in the original game.
        Difficulty::Easy => (PPQ, PPQ * 2, 1, 0.55, f32::INFINITY, PPQ * 2, PPQ),
        Difficulty::Medium => (PPQ / 2, PPQ, 1, 0.40, 0.75, PPQ, PPQ),
        Difficulty::Hard => (PPQ / 4, PPQ / 2, 2, 0.20, 0.45, PPQ / 2, PPQ / 2),
        Difficulty::Expert => (PPQ / 4, PPQ / 4, 2, 0.0, 0.0, PPQ / 4, PPQ / 4),
    };
    Limits { grid, gap, together, weakest, weakest_fade, fade_room, scratch_step }
}

pub fn build(plan: &Plan, d: Difficulty) -> Chart {
    let mut lim = limits(d);
    // Swing makes every second step shorter, and the gap has to fit into that one.
    if lim.gap == SIXTEENTH {
        lim.gap -= plan.swing;
    }
    let on_grid = |t: Tick| t % lim.grid == 0 || lim.grid == SIXTEENTH && (t - plan.swing) % lim.grid == 0;
    // Fades first, since they decide which lanes can be played.
    let mut fader: Vec<FaderChange> = vec![];
    let mut pos = FaderPos::Center;
    for &(f, weight) in &plan.fades {
        if weight >= lim.weakest_fade && f.pos != pos {
            fader.push(f);
            pos = f.pos;
        }
    }
    let at = |t: Tick| fader.iter().rev().find(|f| f.tick <= t).map_or(FaderPos::Center, |f| f.pos);

    let mut cues: Vec<Cue> =
        plan.cues.iter().copied().filter(|c| on_grid(c.tick) && c.strength >= lim.weakest).collect();
    // Strongest first. Ties are broken by tick and lane, so the result does not depend on the input order.
    cues.sort_by(|a, b| {
        b.strength.total_cmp(&a.strength).then(a.tick.cmp(&b.tick)).then(a.lane.index().cmp(&b.lane.index()))
    });
    debug_assert!(cues.iter().all(|c| c.lane != Lane::Red || matches!(c.shape, Shape::Hit | Shape::Hold(_))));
    let mut taken: Vec<Cue> = vec![];
    for mut c in cues {
        if let Shape::Scratch(len, step) = &mut c.shape {
            *step = (*step).max(lim.scratch_step);
            *len -= *len % *step;
            if *len <= 0 {
                continue;
            }
        }
        let end = c.tick + c.shape.len();
        // The lane has to be audible for the whole note, with some room around fades.
        let clear = fader.iter().all(|f| f.tick + lim.fade_room <= c.tick || f.tick >= end + lim.fade_room)
            || (fader.iter().any(|f| f.tick == c.tick) && c.shape == Shape::Hit && d == Difficulty::Expert);
        if !clear || !at(c.tick).lane_audible(c.lane) {
            continue;
        }
        let mut same = 1;
        let fits = taken.iter().all(|t| {
            let t_end = t.tick + t.shape.len();
            if t.tick == c.tick && t.shape == Shape::Hit && c.shape == Shape::Hit {
                same += 1;
                return t.lane != c.lane;
            }
            // One hand plays everything on the platter, so below Expert nothing overlaps a long note.
            let holds = |s: Shape| matches!(s, Shape::Hold(_));
            let layered = d == Difficulty::Expert
                && t.lane != c.lane
                && (holds(t.shape) && c.shape == Shape::Hit || holds(c.shape) && t.shape == Shape::Hit);
            layered || c.tick >= t_end + lim.gap || t.tick >= end + lim.gap
        });
        if fits && same <= lim.together {
            taken.push(c);
        }
    }
    let kind = |s: Shape| match s {
        Shape::Hit => NoteKind::Tap,
        Shape::Hold(len) => NoteKind::Hold { len },
        Shape::Scratch(len, step) => NoteKind::Scratch { len, step, dir: ScratchDir::Any },
        Shape::Free(len) => NoteKind::FreeScratch { len },
    };
    let notes = taken.iter().map(|c| Note { tick: c.tick, lane: c.lane, kind: kind(c.shape) }).collect();
    let mut chart = Chart { notes, fader, effects: plan.effects.clone(), ..Default::default() };
    chart.normalize();
    chart.euphoria = phrases(&chart, plan.bars);
    chart
}

/// Euphoria phrases: up to one every eight bars, on the two busiest bars.
fn phrases(chart: &Chart, bars: i32) -> Vec<Span> {
    let bar = PPQ * 4;
    let count =
        |from: Tick, to: Tick| chart.notes.iter().filter(|n| n.tick >= from && n.tick + n.kind.len() < to).count();
    let crosses = |t: Tick| chart.notes.iter().any(|n| n.tick < t && n.tick + n.kind.len() >= t);
    let mut out = vec![];
    for block in (4..bars - 4).step_by(8) {
        let best = (block..(block + 6).min(bars - 4))
            .map(|b| b * bar)
            .filter(|&t| !crosses(t) && !crosses(t + 2 * bar))
            .max_by_key(|&t| (count(t, t + 2 * bar), -t));
        if let Some(t) = best.filter(|&t| count(t, t + 2 * bar) >= 3) {
            // Ends before the bar line, so that the next note is not included.
            out.push(Span { tick: t, len: 2 * bar - PPQ / 8 });
        }
    }
    out
}

/// Estimated difficulty from 1 to 10.
pub fn level(chart: &Chart, bpm: f64) -> u8 {
    let (Some(a), Some(b)) = (chart.notes.first(), chart.notes.last()) else { return 1 };
    let seconds = ((b.tick - a.tick) as f64 / PPQ as f64 * 60.0 / bpm).max(1.0);
    let moves: usize = chart
        .notes
        .iter()
        .map(|n| if let NoteKind::Scratch { len, step, .. } = n.kind { 1 + (len / step) as usize / 2 } else { 1 })
        .sum::<usize>()
        + 2 * chart.fader.len();
    (moves as f64 / seconds * 2.1 + 0.6).round().clamp(1.0, 10.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> Plan {
        let mut cues = vec![];
        for i in 0..32 * 16 {
            let strength = if i % 4 == 0 {
                0.9
            } else if i % 2 == 0 {
                0.5
            } else {
                0.25
            };
            cues.push(Cue { tick: i * PPQ / 4, lane: Lane::ALL[(i * 7 % 3) as usize], strength, shape: Shape::Hit });
            if i % 64 == 48 {
                cues.push(Cue {
                    tick: i * PPQ / 4,
                    lane: Lane::Green,
                    strength: 1.0,
                    shape: Shape::Scratch(PPQ * 2, PPQ / 4),
                });
            }
            if i % 64 == 16 {
                cues.push(Cue { tick: i * PPQ / 4, lane: Lane::Blue, strength: 0.97, shape: Shape::Hold(PPQ * 2) });
            }
        }
        let fades = (1..8)
            .map(|i| {
                (
                    FaderChange {
                        tick: i * 16 * PPQ,
                        pos: [FaderPos::Center, FaderPos::Left, FaderPos::Right][i as usize % 3],
                    },
                    1.0,
                )
            })
            .collect();
        Plan { cues, fades, effects: vec![], bars: 32, swing: 0 }
    }

    #[test]
    fn harder_means_more_notes_and_every_chart_is_valid() {
        let plan = busy();
        let mut last = 0;
        for d in Difficulty::ALL {
            let c = build(&plan, d);
            c.validate().unwrap();
            assert!(c.notes.len() > last, "{d:?}: {} notes after {last}", c.notes.len());
            assert!(!c.euphoria.is_empty());
            assert_eq!(c.fader.is_empty(), d == Difficulty::Easy);
            last = c.notes.len();
        }
    }

    #[test]
    fn swung_sixteenths_are_kept_where_they_sound() {
        let mut plan = busy();
        plan.swing = 40;
        // Only off-beats, because stronger beats would replace them on Hard.
        plan.cues.retain(|c| c.tick % (PPQ / 2) != 0);
        plan.cues.iter_mut().for_each(|c| c.tick += 40);
        assert!(build(&plan, Difficulty::Medium).notes.is_empty());
        for d in [Difficulty::Hard, Difficulty::Expert] {
            let c = build(&plan, d);
            c.validate().unwrap();
            assert!(c.notes.iter().all(|n| n.tick % (PPQ / 2) == SIXTEENTH + 40), "{d:?}");
        }
    }

    #[test]
    fn no_note_sits_in_a_silent_lane() {
        for d in Difficulty::ALL {
            let c = build(&busy(), d);
            for n in &c.notes {
                for t in [n.tick, n.tick + n.kind.len()] {
                    let pos = c.fader.iter().rev().find(|f| f.tick <= t).map_or(FaderPos::Center, |f| f.pos);
                    assert!(pos.lane_audible(n.lane), "{d:?} {n:?}");
                }
            }
        }
    }

    #[test]
    fn a_perfect_run_hits_everything() {
        use djc_core::{Rules, Session, TempoMap, perfect_run};
        for d in Difficulty::ALL {
            let c = std::sync::Arc::new(build(&busy(), d).compile(&TempoMap::constant(128.0, 0.0)).unwrap());
            let mut s = Session::new(c.clone(), Rules::for_difficulty(d));
            perfect_run(&c).into_iter().for_each(|i| s.input(i));
            s.advance(c.end + 5.0);
            assert!(s.stats().full_combo(), "{d:?}: {:?}", s.stats());
        }
    }
}
