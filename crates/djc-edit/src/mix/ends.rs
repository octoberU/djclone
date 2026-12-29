//! Start and end of the song in the game, which can cut parts of the mix.
//!
//! They only change time zero and the length. Clips, notes and crossfades keep their ticks, so moving the ends back
//! restores everything.

use super::{BAR, Clip, Edge, Mix};
use crate::Project;
use djc_core::{Chart, FaderChange, FaderPos, Span, Tick};
use std::sync::Arc;

impl Mix {
    /// From the first clip (or bar 0 if earlier) to the end of the last one.
    pub fn reach(&self) -> (Tick, Tick) {
        let first = self.clips().map(|c| c.at).min().unwrap_or(0).min(0);
        (first, self.clips().map(Clip::end).max().unwrap_or(0).max(BAR))
    }

    /// Start and end of the song, always at least one bar apart.
    pub fn ends(&self) -> (Tick, Tick) {
        let (first, last) = self.reach();
        let start = self.start.map_or(first, |t| t.clamp(first, last - BAR));
        (start, self.end.map_or(last, |t| t.clamp(start + BAR, last)))
    }

    /// Whether part of the mix is cut at this end.
    pub fn cut(&self, edge: Edge) -> bool {
        let ((first, last), (start, end)) = (self.reach(), self.ends());
        if edge == Edge::Start { start > first } else { end < last }
    }

    /// Sets the start or end, at least a bar from the other one. `None`, or a tick beyond the clips, removes the cut.
    pub fn set_end(&mut self, edge: Edge, to: Option<Tick>) {
        let ((first, last), (start, end)) = (self.reach(), self.ends());
        match edge {
            Edge::Start => self.start = to.map(|t| t.min(end - BAR)).filter(|&t| t > first),
            Edge::End => self.end = to.map(|t| t.max(start + BAR)).filter(|&t| t < last),
        }
    }
}

impl Project {
    /// The part of a chart between the ends of the mix, as published to the game.
    pub fn played(&self, chart: &Arc<Chart>) -> Arc<Chart> {
        let Some(mix) = &self.mix else { return chart.clone() };
        let (start, end) = mix.ends();
        let from = if mix.cut(Edge::Start) { start } else { Tick::MIN };
        let to = if mix.cut(Edge::End) { end } else { Tick::MAX };
        // Return the same allocation if nothing is cut.
        if (from, to) == (Tick::MIN, Tick::MAX) {
            return chart.clone();
        }
        let part = between(chart, from, to);
        if part == **chart { chart.clone() } else { Arc::new(part) }
    }
}

/// Drops notes that are not entirely inside. The crossfader starts in the position it has at `from`.
fn between(chart: &Chart, from: Tick, to: Tick) -> Chart {
    let mut out = chart.clone();
    out.notes.retain(|n| n.tick >= from && n.tick.saturating_add(n.kind.len()) <= to);
    let before = chart.fader.iter().filter(|f| f.tick <= from).max_by_key(|f| f.tick);
    out.fader.retain(|f| f.tick > from && f.tick < to);
    out.spikes.retain(|s| s.tick > from && s.tick < to);
    if let Some(f) = before.filter(|f| f.pos != FaderPos::Center) {
        out.fader.insert(0, FaderChange { tick: from, pos: f.pos });
    }
    let fit = |s: &mut Span| {
        let (a, b) = (s.tick.max(from), s.tick.saturating_add(s.len).min(to));
        *s = Span { tick: a, len: b - a };
        s.len > 0
    };
    out.euphoria.retain_mut(fit);
    out.free_fader.retain_mut(fit);
    out.mix_green.retain_mut(fit);
    out.mix_blue.retain_mut(fit);
    out.effects.retain_mut(|e| fit(&mut e.span));
    out
}

#[cfg(test)]
mod tests {
    use super::super::testing::source;
    use super::*;
    use crate::testing::{project, tap};
    use djc_core::{Difficulty, Lane, Note, NoteKind};

    /// 120 BPM, with one beat before the first bar.
    fn mixed() -> Project {
        let mut p = project();
        p.sources = vec![source(120.0, 100.0), source(120.0, 100.0)];
        p.mix = Some(Mix::new(&mut p.sources));
        let before = p.clone();
        p.keep_loadable(&before);
        p
    }
    fn edit(p: &mut Project, f: impl FnOnce(&mut Mix)) {
        let before = p.clone();
        f(p.mix.as_mut().unwrap());
        p.keep_loadable(&before);
    }

    #[test]
    fn the_song_begins_and_ends_where_it_is_told_to() {
        let mut p = mixed();
        let all = p.song.clone();
        assert_eq!((all.tempo.offset, all.length), (0.5, 100.0));
        edit(&mut p, |m| {
            m.set_end(Edge::Start, Some(8 * BAR));
            m.set_end(Edge::End, Some(20 * BAR));
        });
        // A bar is two seconds.
        assert_eq!((p.song.tempo.seconds(8 * BAR), p.song.length), (0.0, 24.0));
        // The preview stays on the same music, even if that is cut.
        assert!((p.song.preview - (all.preview - 16.5)).abs() < 1e-9);
        edit(&mut p, |m| m.set_end(Edge::Start, None));
        edit(&mut p, |m| m.set_end(Edge::End, None));
        assert!((p.song.preview - all.preview).abs() < 1e-9);
        assert_eq!((p.song.tempo, p.song.length), (all.tempo, all.length));
    }

    #[test]
    fn the_ends_never_meet_and_never_leave_the_clips() {
        let mut p = mixed();
        let m = p.mix.as_mut().unwrap();
        m.set_end(Edge::End, Some(10 * BAR));
        m.set_end(Edge::Start, Some(30 * BAR));
        assert_eq!(m.ends(), (9 * BAR, 10 * BAR));
        m.set_end(Edge::End, Some(0));
        assert_eq!(m.ends(), (9 * BAR, 10 * BAR));
        m.set_end(Edge::Start, Some(-5000));
        assert_eq!((m.start, m.ends().0), (None, -480));
        m.set_end(Edge::End, Some(1000 * BAR));
        assert_eq!(m.end, None);
        // Still a valid range after all clips are removed.
        m.set_end(Edge::Start, Some(30 * BAR));
        m.rows.iter_mut().for_each(|r| r.clips.clear());
        assert_eq!(m.ends(), (0, BAR));
    }

    #[test]
    fn the_game_gets_what_is_between_the_ends() {
        let mut p = mixed();
        let hold = |tick, len| Note { tick, lane: Lane::Blue, kind: NoteKind::Hold { len } };
        let fade = |tick, pos| FaderChange { tick, pos };
        let chart = Arc::new(Chart {
            notes: vec![
                tap(0, Lane::Green),
                hold(BAR - 480, 960),
                tap(BAR, Lane::Green),
                tap(2 * BAR, Lane::Red),
                hold(4 * BAR - 480, 480),
                tap(4 * BAR + 1, Lane::Green),
            ],
            fader: vec![
                fade(0, FaderPos::Right),
                fade(480, FaderPos::Left),
                fade(3 * BAR, FaderPos::Center),
                fade(4 * BAR, FaderPos::Left),
            ],
            euphoria: vec![Span { tick: 0, len: 2 * BAR }, Span { tick: 5 * BAR, len: BAR }],
            ..Default::default()
        });
        assert!(Arc::ptr_eq(&p.played(&chart), &chart));
        edit(&mut p, |m| {
            m.set_end(Edge::Start, Some(BAR));
            m.set_end(Edge::End, Some(4 * BAR));
        });
        let got = p.played(&chart);
        got.check().unwrap();
        assert_eq!(got.notes.iter().map(|n| n.tick).collect::<Vec<_>>(), [BAR, 2 * BAR, 4 * BAR - 480]);
        assert_eq!(got.fader, [fade(BAR, FaderPos::Left), fade(3 * BAR, FaderPos::Center)]);
        assert_eq!(got.euphoria, [Span { tick: BAR, len: BAR }]);
        // Halving the grid scales the ends too.
        p.scale_grid(0.5);
        assert_eq!(p.mix.as_ref().unwrap().ends(), (BAR / 2, 2 * BAR));
    }

    #[test]
    fn left_out_notes_are_told() {
        let mut p = mixed();
        assert!(p.problems().iter().all(|x| !x.blocks));
        edit(&mut p, |m| m.set_end(Edge::Start, Some(BAR)));
        let problems = p.problems();
        assert!(
            problems
                .iter()
                .any(|x| x.blocks && x.text == "All notes lie before the start or after the end of the song"),
            "{problems:?}"
        );
        Arc::make_mut(&mut p.charts.get_mut(&Difficulty::Hard).unwrap().chart).notes.push(tap(BAR, Lane::Blue));
        let problems = p.problems();
        let told = problems.iter().find(|x| x.text.contains("left out")).unwrap();
        assert_eq!(
            (told.text.as_str(), told.blocks),
            ("Hard: 2 notes before the start or after the end are left out of the game", false)
        );
        assert_eq!(told.at, Some((Difficulty::Hard, vec![0, 480])));
        assert!(problems.iter().all(|x| !x.blocks), "{problems:?}");
    }
}
