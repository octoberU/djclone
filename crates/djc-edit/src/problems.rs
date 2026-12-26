use crate::Project;
use crate::files::Published;
use crate::mix::{Mix, Route};
use crate::notes::{Item, Mistake, mistakes};
use djc_core::{Chart, Difficulty, PPQ, Span, TempoMap, Tick};

/// A problem to show in the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    /// The song cannot be published until this is fixed.
    pub blocks: bool,
    /// The chart, and every tick where it occurs.
    pub at: Option<(Difficulty, Vec<Tick>)>,
}

/// Places listed before "and n more".
const NAMED: usize = 3;

impl Project {
    pub fn problems(&self) -> Vec<Problem> {
        let mut found = vec![];
        let song = &self.song;

        if song.tracks.is_empty() {
            found.push(plain(true, "No song is credited".into()));
        }
        for (i, track) in song.tracks.iter().enumerate() {
            let name = if song.tracks.len() == 1 { "The song".into() } else { format!("Song {}", i + 1) };
            // A missing artist is only a warning, since many recordings come without one.
            for (what, value, blocks) in [("title", &track.title, true), ("artist", &track.artist, false)] {
                if value.trim().is_empty() {
                    found.push(plain(blocks, format!("{name} has no {what}")));
                }
            }
        }
        if song.audio.list().iter().all(Option::is_none) {
            found.push(plain(true, "There is no audio".into()));
        }
        if !(0.0..=4.0).contains(&song.gain) {
            found.push(plain(true, "The volume must be between 0 and 4".into()));
        }
        let begins_later = self.mix.as_ref().is_some_and(|m| m.start.is_some());
        if song.preview < 0.0 && !begins_later || (song.length > 0.0 && song.preview >= song.length) {
            found.push(plain(
                false,
                format!("The preview starts outside the song, which is {} long", clock(song.length)),
            ));
        }

        for (source, name) in self.sources.iter().zip(["Song A", "Song B"]) {
            let places: Vec<String> = source.unsure.iter().take(NAMED).map(|&(from, _)| clock(from)).collect();
            if !places.is_empty() {
                found.push(plain(
                    false,
                    format!("{name}: the beat was hard to find from {}. Check its timing in Mix", places.join(", ")),
                ));
            }
        }

        if self.charts.values().all(|s| s.chart.notes.is_empty()) {
            found.push(plain(true, "There are no notes yet".into()));
        } else if self.charts.values().all(|s| self.played(&s.chart).notes.is_empty()) {
            found.push(plain(true, "All notes lie before the start or after the end of the song".into()));
        } else {
            for (difficulty, sheet) in &self.charts {
                let name = difficulty.name();
                if sheet.chart.notes.is_empty() {
                    found.push(plain(false, format!("{name} has no notes, so it is left out of the game")));
                    continue;
                }
                if !(1..=10).contains(&sheet.level) {
                    found.push(plain(false, format!("{name}: the level should be from 1 to 10")));
                }
                // Order is not a problem, since saving normalizes the charts.
                let played = self.played(&sheet.chart);
                let mut chart = Chart::clone(&played);
                chart.normalize();
                // `played` keeps the order of the notes, so one pass finds the ones that were cut.
                let mut kept = played.notes.iter().peekable();
                let mut left: Vec<Tick> =
                    sheet.chart.notes.iter().filter(|n| kept.next_if(|k| k == n).is_none()).map(|n| n.tick).collect();
                if !left.is_empty() {
                    left.sort();
                    let (count, notes) = (left.len(), if left.len() == 1 { "note" } else { "notes" });
                    let text = format!(
                        "{name}: {count} {notes} before the start or after the end {} left out of the game",
                        if count == 1 { "is" } else { "are" }
                    );
                    found.push(Problem { text, blocks: false, at: Some((*difficulty, left)) });
                }
                found.extend(chart_problems(*difficulty, &chart, &song.tempo, song.length));
                if let Some(mix) = &self.mix {
                    let free = chart.notes.iter().filter(|n| n.kind.is_free()).map(|n| n.tick);
                    let ticks: Vec<Tick> = free.filter(|&t| !plays_red(mix, t)).collect();
                    if !ticks.is_empty() {
                        let text = format!(
                            "{}: nothing on red to play in the freestyle at {}",
                            difficulty.name(),
                            times(&song.tempo, &ticks)
                        );
                        found.push(Problem { text, blocks: false, at: Some((*difficulty, ticks)) });
                    }
                    let alone = |s: &&Span| ![Route::Green, Route::Blue].iter().all(|&l| plays(mix, l, s));
                    let ticks: Vec<Tick> = chart.free_fader.iter().filter(alone).map(|s| s.tick).collect();
                    if !ticks.is_empty() {
                        let text = format!(
                            "{}: only one song to mix in the freestyle at {}",
                            difficulty.name(),
                            times(&song.tempo, &ticks)
                        );
                        found.push(Problem { text, blocks: false, at: Some((*difficulty, ticks)) });
                    }
                }
            }
        }

        // Last, the game's own validation, in case it finds something else.
        if !found.iter().any(|p| p.blocks)
            && let Err(text) = Published::of(self, None).song.validate()
        {
            found.push(plain(true, text));
        }
        found
    }
}

/// Whether something on the red lane begins or goes on within half a beat.
fn plays_red(mix: &Mix, tick: Tick) -> bool {
    plays(mix, Route::Red, &Span { tick, len: PPQ / 2 })
}

/// Whether a lane has something to hear in a span.
fn plays(mix: &Mix, lane: Route, s: &Span) -> bool {
    let rows = mix.rows.iter().filter(|r| !r.mute);
    let mut clips = rows.flat_map(|r| r.clips.iter().map(|c| (c.lane.unwrap_or(r.lane), c)));
    clips.any(|(l, c)| l == lane && !c.mute && c.at < s.tick + s.len && c.end() > s.tick)
}

/// A problem without a place in a chart.
fn plain(blocks: bool, text: String) -> Problem {
    Problem { text, blocks, at: None }
}

fn chart_problems(difficulty: Difficulty, chart: &Chart, tempo: &TempoMap, length: f64) -> Vec<Problem> {
    let name = difficulty.name();
    let mut found = vec![];
    let mut report = |blocks, what: &str, mut ticks: Vec<Tick>| {
        ticks.dedup();
        if !ticks.is_empty() {
            found.push(Problem {
                text: format!("{name}: {what} at {}", times(tempo, &ticks)),
                blocks,
                at: Some((difficulty, ticks)),
            });
        }
    };

    let broken = mistakes(chart);
    let places = |m: Mistake| {
        broken
            .iter()
            .filter(|b| b.mistake == m)
            .filter_map(|b| if let Item::Note(tick, _) = b.item { Some(tick) } else { None })
            .collect::<Vec<_>>()
    };
    let overlaps = places(Mistake::Overlap);
    let mut moves: Vec<Tick> = chart.fader.iter().chain(&chart.spikes).map(|f| f.tick).collect();
    moves.sort();
    let same_time: Vec<Tick> = moves.windows(2).filter(|w| w[0] == w[1]).map(|w| w[1]).collect();
    let sound = overlaps.is_empty() && same_time.is_empty();
    report(true, "notes in one lane overlap", overlaps);
    report(true, "crossfader moves on top of each other", same_time);
    if sound && let Err(e) = chart.check() {
        // Rare, so the message of `check` is good enough. The checks below need a valid chart.
        found.push(plain(true, format!("{name}: {e}")));
        return found;
    }

    report(false, "the crossfader silences notes", places(Mistake::Silent));
    report(false, "scratches in the red lane", places(Mistake::RedScratch));
    report(false, "freestyles outside of the red lane", places(Mistake::NoSample));
    report(false, "other notes during a scratch", places(Mistake::Busy));
    report(false, "green or blue notes where the crossfader is free", places(Mistake::Mixed));
    if length > 0.0 {
        report(
            false,
            "notes run past the end of the song",
            chart
                .notes
                .iter()
                .filter(|n| tempo.seconds(n.tick.saturating_add(n.kind.len())) > length)
                .map(|n| n.tick)
                .collect(),
        );
    }
    found
}

/// "0:12, 0:15, 0:20 and 12 more".
fn times(tempo: &TempoMap, ticks: &[Tick]) -> String {
    let named: Vec<String> = ticks.iter().take(NAMED).map(|&t| clock(tempo.seconds(t))).collect();
    match ticks.len().saturating_sub(NAMED) {
        0 => named.join(", "),
        more => format!("{} and {more} more", named.join(", ")),
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{project, tap};
    use djc_core::{FaderChange, FaderPos, Lane, Note, NoteKind, ScratchDir};
    use std::sync::Arc;

    /// At 120 BPM a beat is 480 ticks and half a second.
    fn with(change: impl FnOnce(&mut Chart)) -> Project {
        let mut p = project();
        change(Arc::make_mut(&mut p.charts.get_mut(&Difficulty::Hard).unwrap().chart));
        p
    }
    fn texts(p: &Project, blocks: bool) -> Vec<String> {
        p.problems().into_iter().filter(|p| p.blocks == blocks).map(|p| p.text).collect()
    }

    #[test]
    fn a_good_song_has_none() {
        assert_eq!(project().problems(), vec![]);
    }

    #[test]
    fn missing_facts_block() {
        let mut p = project();
        p.song.tracks[0].title = " ".into();
        p.song.tracks[1].artist.clear();
        p.song.audio = Default::default();
        p.song.gain = 9.0;
        assert_eq!(texts(&p, true), ["Song 1 has no title", "There is no audio", "The volume must be between 0 and 4"]);
        assert_eq!(texts(&p, false), ["Song 2 has no artist"]);
        p = project();
        p.song.audio.green = Some("../../secret.wav".into());
        assert_eq!(texts(&p, true).len(), 1);
    }

    #[test]
    fn empty_charts_block_only_when_all_are() {
        let mut p = with(|c| c.notes.clear());
        assert_eq!(texts(&p, true), ["There are no notes yet"]);
        p.charts.insert(Difficulty::Easy, project().charts[&Difficulty::Hard].clone());
        assert_eq!(texts(&p, true), Vec::<String>::new());
        assert_eq!(texts(&p, false), ["Hard has no notes, so it is left out of the game"]);
    }

    #[test]
    fn overlaps_say_where() {
        let p = with(|c| {
            c.notes = vec![
                Note { tick: 960 * 65, lane: Lane::Green, kind: NoteKind::Hold { len: 480 } },
                tap(960 * 65 + 240, Lane::Green),
            ]
        });
        assert_eq!(texts(&p, true), ["Hard: notes in one lane overlap at 1:05"]);
        let f = |pos| FaderChange { tick: 960, pos };
        let p = with(|c| c.fader = vec![f(FaderPos::Left), f(FaderPos::Right)]);
        assert_eq!(texts(&p, true), ["Hard: crossfader moves on top of each other at 0:01"]);
        let p = with(|c| c.notes[0].tick = -5);
        assert_eq!(texts(&p, true).len(), 1);
    }

    #[test]
    fn a_freestyle_needs_a_sample() {
        use crate::mix::{BAR, Clip, Part, Row, Sound, Voice};
        let mut p =
            with(|c| c.notes = vec![Note { tick: BAR, lane: Lane::Red, kind: NoteKind::Freestyle { len: BAR } }]);
        assert_eq!(texts(&p, false), Vec::<String>::new(), "nobody knows what is in the finished audio");
        let clip = |at| Clip::new(Sound::Song(Voice { song: 0, part: Part::Full }), at, 240, 0);
        for (at, row, lane, fine) in [
            (BAR, Route::Red, None, true),
            (BAR, Route::Green, Some(Route::Red), true),
            (BAR, Route::Green, None, false),
            (BAR + 960, Route::Red, None, false),
        ] {
            let mut mix = Mix::new(&mut p.sources.clone());
            mix.rows = vec![Row::new(None, row, vec![Clip { lane, ..clip(at) }])];
            p.mix = Some(mix);
            let found = texts(&p, false).iter().any(|t| t.contains("nothing on red to play in the freestyle at 0:02"));
            assert_eq!(found, !fine, "{at} {row:?} {lane:?}: {:?}", texts(&p, false));
        }
    }

    #[test]
    fn a_free_crossfader_needs_both_songs() {
        use crate::mix::{BAR, Clip, Part, Row, Sound, Voice};
        let mut p = with(|c| {
            c.notes = vec![tap(BAR + 480, Lane::Red), tap(2 * BAR, Lane::Green)];
            c.free_fader = vec![Span { tick: BAR, len: BAR }];
        });
        assert_eq!(texts(&p, false), Vec::<String>::new());
        let row = |song, lane, at| {
            let clip = Clip::new(Sound::Song(Voice { song, part: Part::Full }), at, BAR, 0);
            Row::new(None, lane, vec![clip])
        };
        for (at, fine) in [(BAR / 2, true), (2 * BAR, false)] {
            let mut mix = Mix::new(&mut p.sources.clone());
            mix.rows = vec![row(0, Route::Green, BAR), row(1, Route::Blue, at)];
            p.mix = Some(mix);
            let found = texts(&p, false).iter().any(|t| t.contains("only one song to mix in the freestyle at 0:02"));
            assert_eq!(found, !fine, "{:?}", texts(&p, false));
        }
        let p = with(|c| {
            c.notes = vec![tap(BAR + 480, Lane::Blue)];
            c.free_fader = vec![Span { tick: BAR, len: BAR }];
        });
        assert_eq!(texts(&p, false), ["Hard: green or blue notes where the crossfader is free at 0:02"]);
    }

    #[test]
    fn order_does_not_matter() {
        assert_eq!(with(|c| c.notes.reverse()).problems(), vec![]);
    }

    #[test]
    fn silent_lanes_are_counted_and_capped() {
        let p = with(|c| {
            c.fader = vec![FaderChange { tick: 960, pos: FaderPos::Left }];
            c.notes = (0..16).map(|i| tap(i * 960, Lane::Blue)).collect();
        });
        assert_eq!(texts(&p, false), ["Hard: the crossfader silences notes at 0:01, 0:02, 0:03 and 12 more"]);
        // A hold that the fader cuts off halfway.
        let p = with(|c| {
            c.fader = vec![FaderChange { tick: 960, pos: FaderPos::Left }];
            c.notes = vec![
                Note { tick: 480, lane: Lane::Blue, kind: NoteKind::Hold { len: 960 } },
                Note { tick: 1920, lane: Lane::Green, kind: NoteKind::Tap },
            ];
        });
        assert_eq!(texts(&p, false), ["Hard: the crossfader silences notes at 0:00"]);
    }

    #[test]
    fn late_notes_and_busy_scratches_warn() {
        let p = with(|c| c.notes = vec![Note { tick: 960 * 99, lane: Lane::Red, kind: NoteKind::Hold { len: 1920 } }]);
        assert_eq!(texts(&p, false), ["Hard: notes run past the end of the song at 1:39"]);
        let p = with(|c| {
            c.notes = vec![
                Note { tick: 0, lane: Lane::Red, kind: NoteKind::Hold { len: 1920 } },
                Note {
                    tick: 960,
                    lane: Lane::Blue,
                    kind: NoteKind::Scratch { len: 960, step: 240, dir: ScratchDir::Any },
                },
            ]
        });
        assert_eq!(texts(&p, false), ["Hard: other notes during a scratch at 0:01"]);
        assert_eq!(texts(&p, true), Vec::<String>::new());
        let p = with(|c| c.notes[1].kind = NoteKind::FreeScratch { len: 480 });
        assert_eq!(texts(&p, false), ["Hard: scratches in the red lane at 0:00"]);
        assert_eq!(p.problems()[0].at, Some((Difficulty::Hard, vec![480])));
    }
}
