//! Where each lane runs at every moment of the song.

use super::camera::UNIT;
use djc_core::{Compiled, FaderPos, Lane};

/// Radius of each lane with the crossfader centered, and pushed to its side.
const HOME: [f32; 3] = [5.29855, 5.16848, 5.03922];
const OUTER: [f32; 3] = [5.3900, 5.16848, 4.9500];
pub const LANES: [Lane; 3] = [Lane::Green, Lane::Red, Lane::Blue];

pub fn radius(lane: Lane, pos: FaderPos) -> f32 {
    let out = matches!((lane, pos), (Lane::Green, FaderPos::Left) | (Lane::Blue, FaderPos::Right));
    if out { OUTER[lane.index()] } else { HOME[lane.index()] }
}

/// Distance the knob travels, in local units.
pub fn throw(lane: Lane) -> f32 {
    (OUTER[lane.index()] - HOME[lane.index()]) * UNIT
}

/// A stretch of lane in one position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub from: f64,
    pub to: f64,
    pub radius: f32,
    /// Audible with the crossfader where the chart wants it.
    pub lit: bool,
}

/// A section of a stem to show on its outer rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hint {
    pub from: f64,
    pub to: f64,
    pub lane: Lane,
}

/// What a lane does in a quick crossfade: it goes `to` another place and back. If that is the same place, it is only
/// heard for a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flick {
    pub time: f64,
    pub from: f32,
    pub to: f32,
}

pub struct Track {
    lanes: [Vec<Stretch>; 3],
    flicks: [Vec<Flick>; 3],
    pub hints: Vec<Hint>,
}

pub(super) fn hints(chart: &Compiled, music: Option<&djc_audio::Music>) -> Vec<Hint> {
    let mut out: Vec<Hint> = vec![];
    for &(from, to) in &chart.free_fader {
        // Each stem gets its own indicators, including both playing or both silent.
        // Keep adjacent cues separate so the gaps between phrases remain visible.
        let before = out.len();
        for &(lane, start, end) in &chart.mix_markers {
            if start < to && end > from {
                out.push(Hint { lane, from: start.max(from), to: end.min(to) });
            }
        }
        if out.len() > before {
            continue;
        }
        if let Some(stems) = music.and_then(|m| m.mix_activity(from, to)) {
            for (lane, spans) in [Lane::Green, Lane::Blue].into_iter().zip(stems) {
                out.extend(spans.into_iter().map(|(from, to)| Hint { lane, from, to }));
            }
            continue;
        }
        let moves = chart.fader.iter().map(|f| f.time).chain(chart.spikes.iter().flat_map(|s| [s.time, s.until]));
        let mut cuts: Vec<f64> = moves.filter(|t| (from..to).contains(t)).chain([from, to]).collect();
        cuts.sort_by(f64::total_cmp);
        for w in cuts.windows(2).filter(|w| w[1] > w[0]) {
            let lane = match chart.mix_at((w[0] + w[1]) / 2.0) {
                FaderPos::Left => Lane::Green,
                FaderPos::Center => continue,
                FaderPos::Right => Lane::Blue,
            };
            match out.last_mut() {
                Some(h) if h.to == w[0] && h.lane == lane && w[0] > from => h.to = w[1],
                _ => out.push(Hint { from: w[0], to: w[1], lane }),
            }
        }
    }
    out
}

impl Track {
    pub fn new(chart: &Compiled) -> Self {
        // Nothing is seen of the lanes where the crossfader is free. They leave as they came to it, and are where they
        // go on long before its end.
        let pos_at = |t: f64| match chart.free_at(t).map(|i| chart.free_fader[i]) {
            Some((from, to)) if t < (from + to) / 2.0 => chart.fader_at(from - 1e-6),
            Some((_, to)) => chart.fader_at(to),
            None => chart.fader_at(t),
        };
        let lanes = LANES.map(|lane| {
            let mut cuts: Vec<f64> = chart.fader.iter().filter(|f| !f.free).map(|f| f.time).collect();
            cuts.extend(chart.free_fader.iter().map(|z| (z.0 + z.1) / 2.0));
            cuts.extend([-1e4, 1e6]);
            cuts.sort_by(f64::total_cmp);
            let mut out: Vec<Stretch> = vec![];
            for w in cuts.windows(2) {
                let mid = (w[0] + w[1]) / 2.0;
                let pos = pos_at(mid);
                let s = Stretch { from: w[0], to: w[1], radius: radius(lane, pos), lit: pos.lane_audible(lane) };
                match out.last_mut() {
                    Some(l) if (l.radius, l.lit) == (s.radius, s.lit) => l.to = s.to,
                    _ => out.push(s),
                }
            }
            out
        });
        let flicks = LANES.map(|lane| {
            let flicks = chart.spikes.iter().filter(|s| !s.free).map(|s| {
                let (from, to) = (radius(lane, s.from), radius(lane, s.pos));
                let shown = from != to || (s.pos.lane_audible(lane) && !s.from.lane_audible(lane));
                shown.then_some(Flick { time: s.time, from, to })
            });
            flicks.flatten().collect()
        });
        Self { lanes, flicks, hints: hints(chart, None) }
    }

    /// Goes on with another track from a time on.
    pub fn join(&mut self, next: &Track, at: f64) {
        for (lane, more) in self.lanes.iter_mut().zip(&next.lanes) {
            lane.retain(|s| s.from < at);
            lane.iter_mut().for_each(|s| s.to = s.to.min(at));
            for s in more.iter().filter(|s| s.to > 0.0) {
                let s = Stretch { from: at + s.from.max(0.0), to: at + s.to, ..*s };
                match lane.last_mut() {
                    Some(l) if (l.radius, l.lit) == (s.radius, s.lit) => l.to = s.to,
                    _ => lane.push(s),
                }
            }
        }
        for (flicks, more) in self.flicks.iter_mut().zip(&next.flicks) {
            flicks.retain(|f| f.time < at);
            flicks.extend(more.iter().map(|f| Flick { time: f.time + at, ..*f }));
        }
    }

    pub fn flicks(&self, lane: Lane, from: f64, to: f64) -> &[Flick] {
        let l = &self.flicks[lane.index()];
        let (a, b) = (l.partition_point(|f| f.time < from), l.partition_point(|f| f.time < to));
        &l[a..b.max(a)]
    }

    /// The stretches overlapping a time window, nearest first.
    pub fn window(&self, lane: Lane, from: f64, to: f64) -> &[Stretch] {
        let l = &self.lanes[lane.index()];
        let a = l.partition_point(|s| s.to <= from);
        let b = l.partition_point(|s| s.from < to);
        &l[a..b.max(a)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, FaderChange, PPQ, TempoMap};

    impl Track {
        fn at(&self, lane: Lane, t: f64) -> Stretch {
            self.window(lane, t, t + 1e-6)[0]
        }
    }

    #[test]
    fn lanes_follow_the_fader() {
        let chart = Chart { fader: vec![FaderChange { tick: 5 * PPQ, pos: FaderPos::Right }], ..Default::default() };
        let t = Track::new(&chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        assert_eq!(t.at(Lane::Blue, 2.2).radius, HOME[2]);
        assert_eq!(t.at(Lane::Blue, 2.6).radius, OUTER[2]);
        assert!(t.at(Lane::Green, 2.2).lit && !t.at(Lane::Green, 2.6).lit);
        assert_eq!(t.window(Lane::Red, 0.0, 10.0).len(), 1);
    }

    #[test]
    fn a_track_goes_on_with_the_next_song() {
        let song = |beat, pos| {
            let chart = Chart { fader: vec![FaderChange { tick: beat * PPQ, pos }], ..Default::default() };
            Track::new(&chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap())
        };
        let mut t = song(4, FaderPos::Left);
        t.join(&song(2, FaderPos::Right), 10.0);
        assert_eq!(t.at(Lane::Green, 9.9).radius, OUTER[0]);
        assert_eq!(t.at(Lane::Green, 10.1).radius, HOME[0]);
        assert_eq!((t.at(Lane::Blue, 10.9).radius, t.at(Lane::Blue, 11.1).radius), (HOME[2], OUTER[2]));
        assert_eq!(t.window(Lane::Red, 0.0, 100.0).len(), 1);
    }

    #[test]
    fn automatic_indicators_use_the_audio_even_when_the_fader_suggests_otherwise() {
        use djc_audio::{Clip, Music};
        let span = |tick, len| djc_core::Span { tick, len };
        let chart = Chart {
            free_fader: vec![span(0, 2 * PPQ), span(2 * PPQ, 2 * PPQ), span(4 * PPQ, 2 * PPQ)],
            fader: vec![FaderChange { tick: 0, pos: FaderPos::Left }],
            mix_green: vec![span(3 * PPQ, PPQ)],
            ..Default::default()
        }
        .compile(&TempoMap::constant(120.0, 0.0))
        .unwrap();
        let mut music = Music::default();
        music.stems[2] = Some(Clip { rate: 1000, frames: vec![[0.5; 2]; 2000] }.into());
        let cues = hints(&chart, Some(&music));
        assert_eq!(
            cues,
            [Hint { lane: Lane::Blue, from: 0.0, to: 1.0 }, Hint { lane: Lane::Green, from: 1.5, to: 2.0 }]
        );
    }

    #[test]
    fn stem_indicators_preserve_overlaps_silences_and_phrase_breaks() {
        let span = |beat, beats| djc_core::Span { tick: beat * PPQ, len: beats * PPQ };
        let chart = Chart {
            free_fader: vec![span(2, 6)],
            fader: vec![FaderChange { tick: 3 * PPQ, pos: FaderPos::Right }],
            mix_green: vec![span(1, 3), span(4, 1)],
            mix_blue: vec![span(3, 1), span(6, 4)],
            ..Default::default()
        };
        let t = Track::new(&chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        let cue = |lane, from, to| Hint { lane, from, to };
        assert_eq!(
            t.hints,
            [
                cue(Lane::Green, 1.0, 2.0),
                cue(Lane::Blue, 1.5, 2.0),
                cue(Lane::Green, 2.0, 2.5),
                cue(Lane::Blue, 3.0, 4.0)
            ]
        );
    }

    #[test]
    fn a_free_crossfader_hides_its_moves_and_shows_hints() {
        let f = |beat, pos| FaderChange { tick: beat * PPQ, pos };
        let chart = Chart {
            fader: vec![f(2, FaderPos::Left), f(4, FaderPos::Right), f(6, FaderPos::Left), f(8, FaderPos::Center)],
            free_fader: vec![djc_core::Span { tick: 4 * PPQ, len: 4 * PPQ }],
            ..Default::default()
        };
        let t = Track::new(&chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        let hint = |from, to, lane| Hint { from, to, lane };
        assert_eq!(t.hints, [hint(2.0, 3.0, Lane::Blue), hint(3.0, 4.0, Lane::Green)]);
        assert_eq!(t.at(Lane::Green, 2.9).radius, OUTER[0], "as before the zone");
        assert_eq!(t.at(Lane::Green, 3.1).radius, HOME[0], "as after it");
        assert_eq!(t.window(Lane::Blue, 1.5, 9.0).len(), 2, "only cut and heard again");
    }

    #[test]
    fn spikes_move_the_lanes_that_the_crossfader_moves() {
        let f = |beat, pos| FaderChange { tick: beat * PPQ, pos };
        let chart = Chart {
            fader: vec![f(5, FaderPos::Left)],
            spikes: vec![f(2, FaderPos::Right), f(7, FaderPos::Center), f(8, FaderPos::Right)],
            ..Default::default()
        };
        let t = Track::new(&chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        let of = |lane| t.flicks(lane, 0.0, 10.0).iter().map(|f| (f.time, f.from, f.to)).collect::<Vec<_>>();
        assert_eq!(of(Lane::Green), [(3.5, OUTER[0], HOME[0]), (4.0, OUTER[0], HOME[0])]);
        assert_eq!(of(Lane::Blue), [(1.0, HOME[2], OUTER[2]), (3.5, HOME[2], HOME[2]), (4.0, HOME[2], OUTER[2])]);
        assert!(of(Lane::Red).is_empty());
        assert_eq!(t.flicks(Lane::Blue, 1.1, 3.6).len(), 1);
    }
}
