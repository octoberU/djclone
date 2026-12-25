//! Converts clips on the beat grid into a playback plan in frames.

use crate::{Material, Materials, RATE, Want};
use djc_audio::{Line, Piece, Plan, Strip};
use djc_core::{FaderChange, Lane, Tick};
use djc_edit::mix::{Clip, Curve, Mix, Row};

/// Which rows are included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ears {
    /// Respects solo and mute.
    Editor,
    /// Every row that is not muted.
    Game,
}

/// Maps playback time to a position in the material, as linear stretches of `(from, to, start, speed)`. `from`, `to`
/// and `t` are seconds since the first bar of the fitted sound, and `t` plays second `start + speed * t` of the
/// material.
pub fn speeds(want: &Want, material: &Material) -> Vec<(f64, f64, f64, f64)> {
    let first_bar = want.fit.first_bar;
    let knots = &want.fit.knots;
    let last = knots.last().map_or(0.0, |k| k.1);
    // Already fitted to these knots. Returned exactly, without rounding errors.
    if material.knots == *knots {
        return vec![(-first_bar, last - first_bar, first_bar, 1.0)];
    }
    // Both maps are piecewise linear, so their composition is linear between the knots of either.
    let along = |knots: &[(f64, f64)], x: f64, back: bool| {
        let side = |k: &(f64, f64)| if back { (k.1, k.0) } else { *k };
        let i = knots[1..knots.len() - 1].partition_point(|k| side(k).0 <= x);
        let (a, b) = (side(&knots[i]), side(&knots[i + 1]));
        a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
    };
    let mut stops: Vec<f64> = knots
        .iter()
        .map(|k| k.1)
        .chain(material.knots.iter().map(|k| along(knots, k.0, false)))
        .filter(|t| (0.0..=last).contains(t))
        .collect();
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|b, a| *b - *a < 1e-6);
    let place = |played: f64| along(&material.knots, along(knots, played, true), false);
    stops
        .windows(2)
        .map(|w| {
            let speed = (place(w[1]) - place(w[0])) / (w[1] - w[0]);
            (w[0] - first_bar, w[1] - first_bar, place(w[0]) - speed * (w[0] - first_bar), speed)
        })
        .collect()
}

struct Grid {
    offset: f64,
    per_tick: f64,
    /// Length of the song in frames.
    end: f64,
}

impl Grid {
    fn frame(&self, tick: f64) -> f64 {
        // Whole frames, so that samples are not interpolated.
        ((self.offset + tick * self.per_tick) * RATE as f64).round()
    }
}

/// Plan of everything that is loaded. `wants` has the target fit of each sound.
pub fn plan(mix: &Mix, wants: &[Want], materials: &Materials, ears: Ears) -> Plan {
    let length = (mix.length() * RATE as f64).ceil();
    let grid = Grid { offset: mix.tempo().offset, per_tick: mix.seconds_per_tick(), end: length };
    let line = |curve: &Curve| Line(curve.0.iter().map(|p| (grid.frame(p.at as f64), p.value)).collect());
    let strip = |row: &Row| {
        let heard = if ears == Ears::Editor { mix.heard(row) } else { !row.mute };
        let clips = row.clips.iter().filter(|c| heard && !c.mute);
        let pieces = clips.flat_map(|c| {
            let want = wants.iter().find(|w| w.sound == c.sound);
            want.zip(materials.get(c.sound)).map_or(vec![], |(w, m)| pieces(c, row, w, m, &grid))
        });
        Strip { gain: row.gain, pieces: pieces.collect(), volume: line(&row.volume), filter: line(&row.filter) }
    };
    Plan {
        rate: RATE,
        length,
        strips: mix.rows.iter().map(strip).collect(),
        lanes: std::array::from_fn(|lane| faded(&mix.auto, lane, &grid)),
    }
}

/// Frames. Sounds cut by the start or end of the song are trimmed by this much, which leaves room for the short fade
/// that avoids a click.
const SOFT: f64 = 72.0;

/// Volume curve of a lane from the automatic crossfader moves.
fn faded(auto: &[FaderChange], lane: usize, grid: &Grid) -> Line {
    // 5 ms before and after the move, to avoid clicks.
    const HALF: f64 = 0.005 * RATE as f64;
    let Some(lane) = Lane::ALL.into_iter().find(|l| l.index() == lane) else { return Line::default() };
    let mut open = true;
    let mut points = vec![];
    for f in auto {
        let now = f.pos.lane_audible(lane);
        if now != open {
            let at = grid.frame(f.tick as f64);
            points.extend([(at - HALF, open as u8 as f32), (at + HALF, now as u8 as f32)]);
            open = now;
        }
    }
    Line(points)
}

fn pieces(clip: &Clip, row: &Row, want: &Want, material: &Material, grid: &Grid) -> Vec<Piece> {
    let rate = RATE as f64;
    let round = clip.span().max(1);
    let lane = clip.lane.unwrap_or(row.lane) as usize;
    let (start, end) = (grid.frame(clip.at as f64), grid.frame(clip.end() as f64));
    let length = |ticks: Tick| ticks as f64 * grid.per_tick * rate;
    let first = if start < 0.0 { SOFT } else { f64::MIN };
    let last = if end > grid.end { grid.end - SOFT } else { f64::MAX };
    let mut out = vec![];
    for at in (clip.at..clip.end()).step_by(round as usize) {
        let (a, b) = (grid.frame(at as f64), grid.frame((at + round).min(clip.end()) as f64));
        // Frame `t` of the mix plays second `base ± t / rate`, counted from the first bar.
        let from = clip.from as f64 * grid.per_tick;
        let (base, way) =
            if clip.reverse { (from + length(round) / rate + a / rate, -1.0) } else { (from - a / rate, 1.0) };
        for (low, high, place, speed) in speeds(want, material) {
            // The stretch in frames of the mix.
            let mut ends = [low, high].map(|s| (s - base) * way * rate);
            ends.sort_by(f64::total_cmp);
            let (from, to) = (ends[0].max(a).max(first), ends[1].min(b).min(last));
            if from < to {
                let mut offset = (place + speed * base) * rate;
                if speed == 1.0 {
                    offset = offset.round();
                }
                out.push(Piece {
                    audio: material.clip.clone(),
                    lane,
                    start: from,
                    end: to,
                    offset,
                    speed: speed * way,
                    gain: clip.gain,
                    fade_in: (start, length(clip.fade_in)),
                    fade_out: (end, length(clip.fade_out)),
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Temp, mixed};
    use crate::wanted;

    #[test]
    fn beats_of_both_songs_line_up() {
        let t = Temp::new("beats");
        let (p, dir) = mixed(&t, 100.0, 125.0);
        let wants = wanted(&p, &dir, &vec![]);
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        assert_eq!(m.failure(), None);
        let mix = p.mix.as_ref().unwrap();
        let out = plan(mix, &wants, &m, Ears::Game).bake();
        let tempo = mix.tempo();
        // Only up to beat 30: the slower song ends after 16 seconds.
        for beat in 1..30 {
            let want = tempo.seconds(beat * 480) * 48_000.0;
            for lane in [0, 2] {
                let near = &out[lane][want as usize - 2000..want as usize + 2000];
                let loudest = near.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
                let at = near.iter().position(|f| f[0].abs() > loudest * 0.4).unwrap() as f64 - 2000.0;
                assert!(loudest > 0.05 && at.abs() < 144.0, "lane {lane}, beat {beat}: {at} frames off, {loudest}");
            }
        }
    }

    #[test]
    fn before_it_is_fitted_a_sound_is_in_time_too() {
        let want = |knots: &[(f64, f64)], first_bar| Want {
            fit: djc_edit::mix::Fit { knots: knots.to_vec(), first_bar },
            ..crate::testing::want()
        };
        let material = |knots: &[(f64, f64)]| Material {
            clip: Default::default(),
            wave: std::sync::Arc::new(djc_analysis::Waveform::mix(&[])),
            knots: knots.to_vec(),
        };
        let w = want(&[(0.0, 0.0), (10.0, 8.0), (20.0, 18.0)], 0.5);
        // Unfitted: the first half plays at 1.25 times the speed.
        let s = speeds(&w, &material(&[(0.0, 0.0), (20.0, 20.0)]));
        assert_eq!(s.len(), 2);
        let near = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| {
            assert!(
                (a.0 - b.0).abs() + (a.1 - b.1).abs() + (a.2 - b.2).abs() + (a.3 - b.3).abs() < 1e-9,
                "{a:?} is not {b:?}"
            )
        };
        near(s[0], (-0.5, 7.5, 0.625, 1.25));
        near(s[1], (7.5, 17.5, 2.5, 1.0));
        // Fitted to another tempo: only the remaining difference.
        let s = speeds(&want(&[(0.0, 0.0), (20.0, 10.0)], 1.0), &material(&[(0.0, 0.0), (20.0, 16.0)]));
        near(s[0], (-1.0, 9.0, 1.6, 1.6));
        assert_eq!(speeds(&w, &material(&w.fit.knots)), [(-0.5, 17.5, 0.5, 1.0)]);
    }

    #[test]
    fn loops_and_reversed_clips_play_the_right_part() {
        let t = Temp::new("rounds");
        let (mut p, dir) = mixed(&t, 120.0, 120.0);
        let mix = p.mix.as_mut().unwrap();
        mix.rows[1].clips.clear();
        let c = &mut mix.rows[0].clips[0];
        // Beats 4 to 8, two and a half times.
        (c.at, c.from, c.len, c.repeat) = (0, 4 * 480, 10 * 480, Some(4 * 480));
        let wants = wanted(&p, &dir, &vec![]);
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        let sound = m.get(wants[0].sound).unwrap().clip.clone();
        let first_bar = (wants[0].fit.first_bar * 48_000.0) as usize;
        let mix = p.mix.as_mut().unwrap();
        let out = plan(mix, &wants, &m, Ears::Game).bake();
        // A beat is 24000 frames. Compared a little after each start, past the fades.
        for (at, from) in [(1000, 4 * 24_000 + 1000), (5 * 24_000, 5 * 24_000), (9 * 24_000 + 50, 5 * 24_000 + 50)] {
            assert_eq!(out[0][at], sound.frames[first_bar + from], "{at}");
        }
        assert!(out[0].get(10 * 24_000 + 100).is_none_or(|f| *f == [0.0; 2]));
        mix.rows[0].clips[0].reverse = true;
        let out = plan(mix, &wants, &m, Ears::Game).bake();
        for (at, from) in [(1000, 8 * 24_000 - 1000), (5 * 24_000, 7 * 24_000)] {
            assert_eq!(out[0][at], sound.frames[first_bar + from], "{at}");
        }
    }

    #[test]
    fn automatic_fades_are_in_the_sound() {
        use djc_core::FaderPos;
        let t = Temp::new("auto");
        let (mut p, dir) = mixed(&t, 120.0, 120.0);
        // Song A for eight beats, then song B.
        p.mix.as_mut().unwrap().auto =
            vec![FaderChange { tick: 0, pos: FaderPos::Left }, FaderChange { tick: 8 * 480, pos: FaderPos::Right }];
        let wants = wanted(&p, &dir, &vec![]);
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        let mix = p.mix.as_ref().unwrap();
        let out = plan(mix, &wants, &m, Ears::Game).bake();
        let loud = |lane: usize, beat: i32| {
            let at = (mix.tempo().seconds(beat * 480) * 48_000.0) as usize;
            out[lane][at + 300..at + 1000].iter().any(|f| f[0].abs() > 0.05)
        };
        assert_eq!([loud(0, 4), loud(2, 4), loud(0, 12), loud(2, 12)], [true, false, false, true]);
    }

    #[test]
    fn what_is_before_the_start_and_after_the_end_is_not_heard() {
        use djc_edit::mix::{BAR, Edge};
        let t = Temp::new("ends");
        let (mut p, dir) = mixed(&t, 120.0, 120.0);
        let wants = wanted(&p, &dir, &vec![]);
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        let all = plan(p.mix.as_ref().unwrap(), &wants, &m, Ears::Game).bake();
        let mix = p.mix.as_mut().unwrap();
        let skipped = (mix.tempo().seconds(2 * BAR) * 48_000.0).round() as usize;
        mix.set_end(Edge::Start, Some(2 * BAR));
        mix.set_end(Edge::End, Some(5 * BAR));
        let cut = plan(mix, &wants, &m, Ears::Game).bake();
        // Three bars of two seconds.
        assert_eq!(cut[0].len(), 6 * 48_000);
        for lane in [0, 2] {
            assert!(cut[lane][200..287_800] == all[lane][skipped + 200..skipped + 287_800], "the same sound, earlier");
            assert_eq!((cut[lane][0], cut[lane][287_999]), ([0.0; 2], [0.0; 2]), "no click");
        }
    }

    #[test]
    fn solo_is_only_for_the_editor() {
        let t = Temp::new("solo");
        let (mut p, dir) = mixed(&t, 120.0, 120.0);
        p.mix.as_mut().unwrap().rows[1].solo = true;
        let wants = wanted(&p, &dir, &vec![]);
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        let count = |ears| {
            plan(p.mix.as_ref().unwrap(), &wants, &m, ears).strips.iter().map(|s| s.pieces.len()).collect::<Vec<_>>()
        };
        assert_eq!((count(Ears::Editor), count(Ears::Game)), (vec![0, 1, 0], vec![1, 1, 0]));
    }
}
