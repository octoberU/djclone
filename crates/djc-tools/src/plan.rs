//! Finds playable events in a recording.

use crate::autochart::{Cue, Plan, Shape};
use djc_analysis::{Beat, Onsets};
use djc_core::{Effect, EffectZone, FaderChange, FaderPos, Lane, PPQ, Span, Tick};

/// A sixteenth note.
const STEP: Tick = PPQ / 4;

/// Delay of the off-beat sixteenths in ticks. 0 is straight, a third of a step is triplet swing.
fn swing(o: &Onsets, beat: Beat) -> Tick {
    let step = 60.0 / beat.bpm / 4.0;
    let v = o.total();
    let steps = ((v.len() as f64 / o.rate - beat.offset) / step).max(0.0) as usize;
    // 8 ms tolerance.
    let reach = 0.008 * o.rate;
    let strength = |late: Tick| {
        (1..steps)
            .step_by(2)
            .map(|i| Onsets::peak(&v, o.index(beat.offset + (i as f64 + late as f64 / STEP as f64) * step), reach))
            .sum::<f32>()
    };
    let best = (0..=STEP * 2 / 5).step_by(4).max_by(|a, b| strength(*a).total_cmp(&strength(*b))).unwrap_or(0);
    // A shift of a few milliseconds is just the attack of the sounds, not swing.
    if best as f64 / STEP as f64 * step > 0.015 && strength(best) > strength(0) * 1.2 { best } else { 0 }
}

pub fn plan(o: &Onsets, beat: Beat) -> Plan {
    let step = 15.0 / beat.bpm;
    let length = o.bands[0].len() as f64 / o.rate;
    let bars = ((length - beat.offset) / (step * 16.0)).floor().max(0.0) as i32;
    let steps = (bars * 16) as usize;
    let swing = swing(o, beat);
    let at = |i: f64| o.index(beat.offset + i * step);
    let late = |i: usize| if i % 2 == 1 { swing as f64 / STEP as f64 } else { 0.0 };
    let grid: [Vec<f32>; 3] = std::array::from_fn(|b| {
        (0..steps)
            .map(|i| {
                Onsets::peak(&o.bands[b], at(i as f64 + late(i)), step * o.rate * if swing > 0 { 0.2 } else { 0.3 })
            })
            .collect()
    });
    let level: [Vec<f32>; 3] = std::array::from_fn(|b| {
        (0..steps).map(|i| Onsets::mean(&o.level[b], at(i as f64), at(i as f64 + 1.0))).collect()
    });

    let mut cues = vec![];
    for lane in Lane::ALL {
        let (g, l) = (&grid[lane.index()], &level[lane.index()]);
        for i in 0..steps {
            // Relative to the two bars around it, so quiet passages get notes too.
            let near = &g[i.saturating_sub(16)..(i + 16).min(steps)];
            let top = near.iter().copied().fold(0.12, f32::max);
            let mean = near.iter().sum::<f32>() / near.len() as f32;
            let s = (g[i] - mean * 0.8) / (top - mean * 0.8).max(0.05);
            let neighbour = g.get(i + 1).copied().unwrap_or(0.0).max(if i > 0 { g[i - 1] } else { 0.0 });
            if s < 0.35 || g[i] < neighbour * 0.75 || l[i] < 0.12 {
                continue;
            }
            let place = [0.12, -0.15, 0.0, -0.15][i % 4] + if i % 16 == 0 { 0.05 } else { 0.0 };
            // Red gets a lower weight when lanes compete.
            let strength = (s * 0.75 + place - if lane == Lane::Red { 0.06 } else { 0.0 }).clamp(0.02, 0.95);
            // A strong onset that keeps sounding with nothing after it becomes a hold.
            let quiet =
                (1..=16).take_while(|k| i + k < steps && g[i + k] < g[i] * 0.45 && l[i + k] > l[i] * 0.6).count();
            let shape = if lane != Lane::Red && i % 4 == 0 && quiet >= 8 {
                Shape::Hold((quiet as Tick / 4 * 4) * STEP - STEP / 2)
            } else {
                Shape::Hit
            };
            cues.push(Cue { tick: i as Tick * STEP + if i % 2 == 1 { swing } else { 0 }, lane, strength, shape });
        }
    }

    let loud = |bar: i32| {
        (0..16)
            .map(|i| level.iter().map(|l| l.get((bar * 16) as usize + i).copied().unwrap_or(0.0)).sum::<f32>())
            .sum::<f32>()
            / 48.0
    };
    let mut fades = vec![];
    let mut effects = vec![];
    for block in 1..bars / 8 {
        let start = block * 8;
        if loud(start + 7) < 0.15 {
            continue;
        }
        // A scratch at the end of every eight bars.
        let tick = (start + 7) * 16 * STEP;
        let shape = match block % 3 {
            0 => Shape::Free(12 * STEP),
            1 => Shape::Scratch(8 * STEP, STEP),
            _ => Shape::Scratch(12 * STEP, 2 * STEP),
        };
        cues.push(Cue { tick, lane: if block % 2 == 0 { Lane::Green } else { Lane::Blue }, strength: 1.0, shape });
        // Crossfades in the middle of every other block.
        if block % 2 == 1 {
            let side = if block % 4 == 1 { FaderPos::Left } else { FaderPos::Right };
            let mut fade = |bar: i32, half: i32, pos, weight| {
                fades.push((FaderChange { tick: (bar * 16 + half * 8) * STEP, pos }, weight))
            };
            fade(start + 2, 0, side, 1.0);
            fade(start + 3, 0, if side == FaderPos::Left { FaderPos::Right } else { FaderPos::Left }, 0.5);
            fade(start + 3, 1, side, 0.5);
            fade(start + 4, 0, FaderPos::Center, 1.0);
        }
        // Effect zones in the others, where the crossfader stays in the middle and a hand is free.
        if block % 2 == 0 {
            let effect = Effect::ALL[effects.len() % Effect::ALL.len()];
            let lane = [None, Some(Lane::Green), None, Some(Lane::Blue)][effects.len() % 4];
            effects.push(EffectZone { span: Span { tick: (start + 2) * 16 * STEP, len: 4 * 16 * STEP }, lane, effect });
        }
    }
    Plan { cues, fades, effects, bars, swing }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::voices::{RATE, Voice, play};
    use djc_audio::Clip;

    /// A simple drum beat with a given tempo and offset.
    fn beat(bpm: f64, offset: f64) -> Clip {
        let mut frames = vec![[0.0; 2]; RATE as usize * 70];
        let b = 60.0 / bpm;
        for i in 0..(66.0 / b) as usize {
            let at = offset + i as f64 * b;
            if i % 2 == 0 {
                play(&mut frames, Voice::Kick, at, 0.3, 0.0, if i % 4 == 0 { 1.0 } else { 0.8 }, 0.0, 1);
            } else {
                play(&mut frames, Voice::Snare, at, 0.15, 0.0, 0.6, 0.0, 2);
            }
            play(&mut frames, Voice::Hat, at + b / 2.0, 0.05, 0.0, 0.3, 0.0, 3);
            // The chord changes with the bar, which marks the downbeat.
            play(&mut frames, Voice::Pad, at, b as f32, [45.0, 52.0, 48.0, 55.0][i / 4 % 4], 0.3, 0.0, 4);
        }
        Clip { rate: RATE, frames }
    }

    #[test]
    fn swing_is_measured_and_straight_songs_stay_straight() {
        for late in [0.0, 1.0 / 3.0] {
            let (step, mut clip) = (60.0 / 120.0 / 4.0, beat(120.0, 0.5));
            for i in (1..66 * 8 - 8).step_by(2) {
                play(&mut clip.frames, Voice::Hat, 0.5 + (i as f64 + late) * step, 0.04, 0.0, 0.5, 0.0, i as u32);
            }
            let found = swing(&Onsets::new(&clip), Beat { bpm: 120.0, offset: 0.5, clarity: 2.0 });
            assert!((found - (late * STEP as f64) as Tick).abs() <= 6, "{late}: {found}");
        }
    }
}
