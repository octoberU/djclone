//! Putting a move into a project.

use super::{Board, Made, Move, Put, STEP};
use crate::Project;
use crate::mix::{Clip, Edge, Mix, Route, Row, Sound, Voice, fader_at, paint_fader};
use djc_core::{Chart, Difficulty, EffectZone, FaderChange, FaderPos, Note, NoteKind, Span, Spike, Tick};
use std::sync::Arc;

impl Made {
    pub fn chart(&self, difficulty: Difficulty) -> &Chart {
        &self.charts[difficulty as usize]
    }

    /// Replaces the sound and the notes of its section, in every difficulty the song has.
    pub fn place(&self, project: &mut Project) {
        if let Some(mix) = &mut project.mix {
            self.sound(mix);
        }
        for (&difficulty, sheet) in &mut project.charts {
            sheet.chart = Arc::new(self.notes(&sheet.chart, difficulty));
        }
    }

    /// Replaces what the mix plays in the section. Everything else stays, and so does what is muted.
    pub fn sound(&self, mix: &mut Mix) {
        let (from, to) = self.span;
        let ends = mix.ends();
        let inside = |c: &Clip| !c.mute && c.at < to && c.end() > from;
        for at in [from, to] {
            let rows = mix.rows.iter().filter(|r| !r.mute);
            let cut: Vec<u32> = rows.flat_map(|r| &r.clips).filter(|c| inside(c)).map(|c| c.id).collect();
            mix.slice(&cut, at);
        }
        mix.rows.iter_mut().filter(|r| !r.mute).for_each(|r| r.clips.retain(|c| !inside(c)));
        // The crossfader belongs to the player here.
        paint_fader(&mut mix.auto, from, to, FaderPos::Center);
        for p in &self.puts {
            let (at, end) = (from + p.at * STEP, (from + (p.at + p.len) * STEP).min(to));
            if at < end {
                // A sample leaves the row of its stem, but stays as loud.
                let level = mix.rows.iter().find(|r| p.sample && r.of == Some(p.voice)).map_or(1.0, |r| r.gain);
                let i = if p.sample { samples_row(mix) } else { row_of(mix, p) };
                let row = &mut mix.rows[i];
                let lane = (p.lane != row.lane).then_some(p.lane);
                row.clips.push(Clip {
                    gain: p.gain * level,
                    lane,
                    ..Clip::new(Sound::Song(p.voice), at, end - at, p.from)
                });
            }
        }
        mix.number();
        // The first or last clip may be gone now, but the song is as long as before.
        for (edge, was, is) in [(Edge::Start, ends.0, mix.ends().0), (Edge::End, ends.1, mix.ends().1)] {
            if was != is {
                mix.set_end(edge, Some(was));
            }
        }
    }

    /// A chart with the notes of its section replaced.
    pub fn notes(&self, chart: &Chart, difficulty: Difficulty) -> Chart {
        let (from, to) = self.span;
        let mine = self.chart(difficulty);
        let mut out = chart.clone();
        out.notes.retain_mut(|n| !(from..to).contains(&n.tick) && (n.tick >= to || ends_by(n, from)));
        out.notes.extend(&mine.notes);
        out.notes.sort_by_key(|n| (n.tick, n.lane.index()));

        let after = fader_at(&chart.fader, to);
        out.fader.retain(|f| !(from..=to).contains(&f.tick));
        out.fader.extend(&mine.fader);
        out.fader.push(FaderChange { tick: to, pos: after });
        out.spikes.retain(|f| !(from..to).contains(&f.tick));
        out.spikes.extend(&mine.spikes);
        out.effects.retain_mut(|e| {
            if e.span.tick < from {
                e.span.len = e.span.len.min(from - e.span.tick);
            }
            !(from..to).contains(&e.span.tick)
        });
        out.effects.extend(&mine.effects);
        for (out, added) in [
            (&mut out.free_fader, &mine.free_fader),
            (&mut out.mix_green, &mine.mix_green),
            (&mut out.mix_blue, &mine.mix_blue),
        ] {
            out.retain_mut(|s| {
                if s.tick < from {
                    s.len = s.len.min(from - s.tick);
                }
                !(from..to).contains(&s.tick)
            });
            out.extend(added);
        }
        out.normalize();
        out
    }

    /// Whether this is what a chart has in the section.
    fn is_in(&self, chart: &Chart, difficulty: Difficulty) -> bool {
        let (from, to) = self.span;
        let within = |t: Tick| (from..to).contains(&t);
        let mine = self.chart(difficulty);
        chart.notes.iter().filter(|n| within(n.tick)).eq(&mine.notes)
            && chart.spikes.iter().filter(|s| within(s.tick)).eq(&mine.spikes)
            && chart.effects.iter().filter(|e| within(e.span.tick)).eq(&mine.effects)
            && chart.mix_green.iter().filter(|s| within(s.tick)).eq(&mine.mix_green)
            && chart.mix_blue.iter().filter(|s| within(s.tick)).eq(&mine.mix_blue)
            && chart.free_fader.iter().filter(|s| within(s.tick)).eq(&mine.free_fader)
            && mine
                .fader
                .iter()
                .map(|f| f.tick)
                .chain(chart.fader.iter().map(|f| f.tick).filter(|&t| within(t)))
                .all(|t| fader_at(&chart.fader, t) == fader_at(&mine.fader, t))
    }
}

/// Shortens a note that would go on past a place. False if nothing is left of it.
fn ends_by(n: &mut Note, place: Tick) -> bool {
    let room = place - n.tick;
    if n.kind.len() <= room {
        return true;
    }
    match &mut n.kind {
        NoteKind::Hold { len }
        | NoteKind::SlowScratch { len, .. }
        | NoteKind::FreeScratch { len }
        | NoteKind::Freestyle { len } => *len = room,
        NoteKind::Scratch { len, step, .. } => *len = room / *step * *step,
        NoteKind::Tap => {}
    }
    !n.kind.is_empty()
}

/// A chart as it is played when the song goes on somewhere else: up to a place, and then one stretch after the other.
pub fn tape(chart: &Chart, until: Tick, stretches: &[(Tick, Tick)]) -> Chart {
    let mut out = Chart::default();
    let mut add = |(from, to): (Tick, Tick), by: Tick| {
        let within = |t: Tick| (from..to).contains(&t);
        for n in chart.notes.iter().filter(|n| within(n.tick)) {
            let mut n = *n;
            if ends_by(&mut n, to) {
                out.notes.push(Note { tick: n.tick + by, ..n });
            }
        }
        let start = FaderChange { tick: from, pos: fader_at(&chart.fader, from) };
        let fades = chart.fader.iter().filter(|f| within(f.tick) && f.tick > from).copied();
        out.fader.extend(std::iter::once(start).chain(fades).map(|f| FaderChange { tick: f.tick + by, ..f }));
        let spikes = chart.spikes.iter().filter(|f| within(f.tick));
        out.spikes.extend(spikes.map(|s| Spike { tick: s.tick + by, ..*s }));
        let cut = |s: &Span| Span { tick: s.tick + by, len: s.len.min(to - s.tick) };
        out.euphoria.extend(chart.euphoria.iter().filter(|s| within(s.tick)).map(cut));
        out.mix_green.extend(chart.mix_green.iter().filter(|s| within(s.tick)).map(cut));
        out.mix_blue.extend(chart.mix_blue.iter().filter(|s| within(s.tick)).map(cut));
        out.free_fader.extend(chart.free_fader.iter().filter(|s| within(s.tick)).map(cut));
        let effects = chart.effects.iter().filter(|e| within(e.span.tick));
        out.effects.extend(effects.map(|e| EffectZone { span: cut(&e.span), ..*e }));
    };
    add((Tick::MIN / 2, until), 0);
    let mut at = until;
    for &(from, to) in stretches {
        add((from, to), at - from);
        at += to - from;
    }
    out.fader.retain(|f| f.tick > Tick::MIN / 2);
    out.normalize();
    out
}

impl Board {
    /// The move that a chart has in a section, if it was made here and not changed since. `guess` is tried first.
    pub fn placed(&self, spot: usize, chart: &Chart, difficulty: Difficulty, guess: Option<Move>) -> Option<Move> {
        if self.notes_in(spot, chart) == 0 {
            return None;
        }
        guess.into_iter().chain(Move::ALL).find(|&m| self.make(spot, m, [0; 2]).is_in(chart, difficulty))
    }

    /// Number of notes that begin in a section.
    pub fn notes_in(&self, spot: usize, chart: &Chart) -> usize {
        let s = &self.spots[spot];
        chart.notes.iter().filter(|n| (s.at..s.end).contains(&n.tick)).count()
    }

    /// Whether two versions of a project differ in a section.
    pub fn differs(&self, spot: usize, a: &Project, b: &Project) -> bool {
        let s = &self.spots[spot];
        let within = |t: Tick| (s.at..s.end).contains(&t);
        let mine = |p: &Project| {
            // What is heard, however the clips are cut before and after.
            let rows = p.mix.iter().flat_map(|m| &m.rows).filter(|r| !r.mute);
            let clips = rows.flat_map(|r| r.clips.iter().map(move |c| (r.lane, c)));
            let clips = clips.filter(|(_, c)| c.at < s.end && c.end() > s.at).map(|(lane, c)| {
                let start = c.at.max(s.at);
                let from = c.from + start - c.at;
                (c.lane.unwrap_or(lane), c.sound, start, c.end().min(s.end), from, c.gain.to_bits(), c.mute)
            });
            let clips: Vec<_> = clips.collect();
            let charts = p.charts.iter().map(|(&d, s)| {
                let fader: Vec<_> = s.chart.fader.iter().filter(|f| within(f.tick)).copied().collect();
                (d, s.chart.notes.iter().filter(|n| within(n.tick)).copied().collect::<Vec<_>>(), fader)
            });
            (clips, charts.collect::<Vec<_>>())
        };
        mine(a) != mine(b)
    }

    /// Writes the notes of some moves for one more difficulty. Their sound is there already.
    pub fn fill(&self, project: &mut Project, moves: &[(usize, Move)], difficulty: Difficulty) {
        let Some(sheet) = project.charts.get_mut(&difficulty) else { return };
        for &(spot, what) in moves {
            sheet.chart = Arc::new(self.make(spot, what, [0; 2]).notes(&sheet.chart, difficulty));
        }
    }
}

/// A row that sounds like it was left: nothing mutes, moves or filters it.
fn plain(r: &Row) -> bool {
    !r.mute && r.volume.is_empty() && r.filter.is_empty()
}

/// The row of a stem. One that is muted or automated stays as it is and gets a neighbour.
fn row_of(mix: &mut Mix, p: &Put) -> usize {
    let mine = |r: &Row| r.of == Some(p.voice);
    if let Some(i) = mix.rows.iter().position(|r| mine(r) && plain(r)) {
        return i;
    }
    let old = mix.rows.iter().position(mine);
    let gain = old.map_or(1.0, |i| mix.rows[i].gain);
    let at = old.map_or(mix.rows.len(), |i| i + 1);
    mix.rows.insert(at, Row { gain, ..Row::new(Some(p.voice), p.lane, vec![]) });
    at
}

fn samples_row(mix: &mut Mix) -> usize {
    mix.rows.iter().position(|r| r.of.is_none() && r.lane == Route::Red && plain(r)).unwrap_or_else(|| {
        mix.rows.push(Row::new(None, Route::Red, vec![]));
        mix.rows.len() - 1
    })
}

/// The stems that moves are made of.
pub fn stems() -> impl Iterator<Item = Voice> {
    [0, 1].into_iter().flat_map(|song| crate::mix::Part::STEMS.map(|part| Voice { song, part }))
}
