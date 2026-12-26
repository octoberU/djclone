//! The mix: rows of clips on one beat grid.
//!
//! All positions are in ticks of the mix. Songs are stretched to its tempo, so positions inside a song use the same
//! ticks, counted from its first bar.

mod clips;
mod curve;
mod ends;
mod fader;
mod key;
mod start;
mod stems;
mod tempo;

pub use clips::Edge;
pub use curve::{Curve, Point};
pub use fader::{alternate, fader_at, move_fader, paint_fader, remove_fader, set_fader};
pub use start::Start;
pub use tempo::{Fit, MatchedTempo, main_bpm, match_tempo};

use crate::Source;
use djc_core::{FaderChange, PPQ, TempoMap, Tick};
use serde::{Deserialize, Serialize};

pub const BAR: Tick = 4 * PPQ;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// The whole recording.
    Full,
    Drums,
    Bass,
    Vocals,
    Other,
}

impl Part {
    pub const STEMS: [Part; 4] = [Part::Drums, Part::Bass, Part::Vocals, Part::Other];
    pub fn name(self) -> &'static str {
        ["Full song", "Drums", "Bass", "Vocals", "Other"][self as usize]
    }
}

/// A song or one of its stems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Voice {
    /// Index into `Project::sources`.
    pub song: usize,
    pub part: Part,
}

/// What a clip plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    Song(Voice),
    /// Index into [`Mix::samples`]. Samples are never stretched.
    Sample(usize),
}

/// The lane a sound belongs to, which decides when the game mutes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// Song A.
    Green,
    /// Samples.
    Red,
    /// Song B.
    Blue,
    /// Never muted.
    Backing,
}

impl Route {
    /// Same order as [`djc_song::Stems::list`].
    pub const ALL: [Route; 4] = [Route::Green, Route::Red, Route::Blue, Route::Backing];
    /// File name of the lane in the song folder.
    pub fn file(self) -> &'static str {
        ["green.wav", "red.wav", "blue.wav", "backing.wav"][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Unique in the mix.
    pub id: u32,
    pub sound: Sound,
    pub at: Tick,
    pub len: Tick,
    /// Start within the sound. Negative before the first bar.
    pub from: Tick,
    /// Length of the loop, if it repeats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Tick>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_in: Tick,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fade_out: Tick,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    /// Overrides the lane of the row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<Route>,
}

impl Clip {
    pub fn new(sound: Sound, at: Tick, len: Tick, from: Tick) -> Self {
        Self {
            id: 0,
            sound,
            at,
            len,
            from,
            repeat: None,
            fade_in: 0,
            fade_out: 0,
            gain: 1.0,
            mute: false,
            reverse: false,
            lane: None,
        }
    }
    pub fn end(&self) -> Tick {
        self.at.saturating_add(self.len)
    }
    /// How much of the sound it uses: all of its length, unless it repeats.
    pub fn span(&self) -> Tick {
        self.repeat.map_or(self.len, |r| r.min(self.len))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: u32,
    /// The song or stem the row was made for, `None` for the samples row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Voice>,
    pub lane: Route,
    #[serde(default = "one")]
    pub gain: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub mute: bool,
    /// Only affects the editor.
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    pub clips: Vec<Clip>,
    #[serde(default, skip_serializing_if = "Curve::is_empty")]
    pub volume: Curve,
    /// -1 is a full low-pass, 1 a full high-pass.
    #[serde(default, skip_serializing_if = "Curve::is_empty")]
    pub filter: Curve,
}

impl Row {
    pub(crate) fn new(of: Option<Voice>, lane: Route, clips: Vec<Clip>) -> Self {
        Self {
            id: 0,
            of,
            lane,
            gain: 1.0,
            mute: false,
            solo: false,
            clips,
            volume: Curve::default(),
            filter: Curve::default(),
        }
    }
}

/// A sound file for the samples row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Relative to the song folder.
    pub file: String,
    pub name: String,
    /// Seconds.
    pub length: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mix {
    /// Constant. The songs are fitted to it.
    pub bpm: f64,
    /// The tempo was entered by hand, so it stays when the tempo of a song is corrected.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fixed: bool,
    pub rows: Vec<Row>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<Sample>,
    /// Automatic crossfader moves. They are rendered into the audio and are the same at every difficulty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auto: Vec<FaderChange>,
    /// Start and end of the song in the game if they were moved. See [`Mix::ends`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Tick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Tick>,
}

fn one() -> f32 {
    1.0
}
fn is_false(v: &bool) -> bool {
    !v
}
fn is_zero(v: &Tick) -> bool {
    *v == 0
}

/// Start and end of a recording in ticks of the mix.
pub fn extent(source: &Source) -> (Tick, Tick) {
    let at = |t: f64| source.tempo.ticks(t) * source.fold;
    // Round outwards to whole ticks, with a margin for rounding errors.
    ((at(0.0) + 1e-6).floor() as Tick, (at(source.length) - 1e-6).ceil() as Tick)
}

impl Mix {
    /// One row per song and an empty one for samples. Sets `fold` of the sources.
    pub fn new(sources: &mut [Source]) -> Self {
        let matched = match_tempo(sources);
        sources.iter_mut().zip(&matched.folds).for_each(|(s, f)| s.fold = *f);
        let mut rows: Vec<Row> = sources
            .iter()
            .enumerate()
            .map(|(song, s)| {
                let (from, to) = extent(s);
                let voice = Voice { song, part: Part::Full };
                Row::new(
                    Some(voice),
                    [Route::Green, Route::Blue][song.min(1)],
                    vec![Clip::new(Sound::Song(voice), from, (to - from).max(1), from)],
                )
            })
            .collect();
        rows.push(Row::new(None, Route::Red, vec![]));
        let mut mix =
            Self { bpm: matched.bpm, fixed: false, rows, samples: vec![], auto: vec![], start: None, end: None };
        mix.number();
        mix
    }

    /// A mix of the finished stems, to show and play songs that have no recordings.
    pub fn finished(song: &djc_song::SongFile) -> Self {
        let length = song.tempo.ticks(song.length).ceil() as Tick;
        let from = song.tempo.ticks(0.0).floor() as Tick;
        let (mut rows, mut samples) = (vec![], vec![]);
        for (lane, file) in Route::ALL.into_iter().zip(song.audio.list()) {
            let Some(file) = file else { continue };
            rows.push(Row::new(
                None,
                lane,
                vec![Clip::new(Sound::Sample(samples.len()), from, (length - from).max(1), 0)],
            ));
            samples.push(Sample {
                file: file.into(),
                name: ["Green", "Red", "Blue", "Backing"][lane as usize].into(),
                length: song.length,
            });
        }
        let mut mix = Self {
            bpm: main_bpm(&song.tempo, song.length),
            fixed: true,
            rows,
            samples,
            auto: vec![],
            start: None,
            end: None,
        };
        mix.number();
        mix
    }

    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.rows.iter().flat_map(|r| &r.clips)
    }
    pub fn clip(&self, id: u32) -> Option<&Clip> {
        self.clips().find(|c| c.id == id)
    }

    pub fn seconds_per_tick(&self) -> f64 {
        60.0 / self.bpm / PPQ as f64
    }

    /// Time zero is the start of the song, not the first bar.
    pub fn tempo(&self) -> TempoMap {
        TempoMap::constant(self.bpm, -self.ends().0 as f64 * self.seconds_per_tick())
    }

    /// Seconds.
    pub fn length(&self) -> f64 {
        self.tempo().seconds(self.ends().1)
    }

    /// Whether the lane has any clips.
    pub fn uses(&self, lane: Route) -> bool {
        self.rows.iter().any(|r| r.clips.iter().any(|c| c.lane.unwrap_or(r.lane) == lane))
    }

    /// Whether the row is audible in the editor.
    pub fn heard(&self, row: &Row) -> bool {
        !row.mute && (row.solo || !self.rows.iter().any(|r| r.solo))
    }

    /// Assigns new ids to rows and clips where the id is 0 or already taken.
    pub(crate) fn number(&mut self) {
        let mut next = self
            .rows
            .iter()
            .map(|r| r.id)
            .chain(self.clips().map(|c| c.id))
            .max()
            .unwrap_or(0)
            .max(self.rows.len() as u32)
            + 1;
        let mut seen = std::collections::HashSet::new();
        let ids =
            self.rows.iter_mut().flat_map(|r| std::iter::once(&mut r.id).chain(r.clips.iter_mut().map(|c| &mut c.id)));
        for id in ids {
            if *id == 0 || !seen.insert(*id) {
                *id = next;
                seen.insert(next);
                next += 1;
            }
        }
    }

    /// Clamps or drops invalid values, so that a saved mix can be loaded again.
    pub(crate) fn keep_loadable(&mut self, before: Option<&Mix>, sources: usize) {
        if !(self.bpm.is_finite() && (20.0..=400.0).contains(&self.bpm)) {
            self.bpm = before.map_or(120.0, |m| m.bpm);
        }
        let samples = self.samples.len();
        let level = |v: f32| if v.is_finite() { v.clamp(0.0, 4.0) } else { 1.0 };
        const FAR: Tick = djc_core::chart::MAX_TICK;
        for row in &mut self.rows {
            row.gain = level(row.gain);
            row.volume.tidy(0.0, 2.0);
            row.filter.tidy(-1.0, 1.0);
            row.clips.retain(|c| match c.sound {
                Sound::Song(v) => v.song < sources,
                Sound::Sample(i) => i < samples,
            });
            for c in &mut row.clips {
                c.at = c.at.clamp(-FAR, FAR);
                c.len = c.len.clamp(1, FAR);
                c.from = c.from.clamp(-FAR, FAR);
                c.repeat = c.repeat.filter(|&r| r > 0 && r <= FAR);
                (c.fade_in, c.fade_out) = (c.fade_in.clamp(0, c.len), c.fade_out.clamp(0, c.len));
                c.gain = level(c.gain);
            }
            row.clips.sort_by_key(|c| (c.at, c.id));
        }
        self.start = self.start.map(|t| t.clamp(-FAR, FAR));
        self.end = self.end.map(|t| t.clamp(-FAR, FAR));
        self.auto.retain(|f| (0..=FAR).contains(&f.tick));
        fader::tidy(&mut self.auto);
        self.number();
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A song with its first bar at 0.5 s.
    pub fn source(bpm: f64, length: f64) -> Source {
        Source {
            tempo: TempoMap::constant(bpm, 0.5),
            length,
            ..Source::new("sources/x.mp3", TempoMap::constant(120.0, 0.0), 1.0)
        }
    }

    /// Two songs of 100 seconds at 120 and 90 BPM.
    pub fn mix() -> (Mix, Vec<Source>) {
        let mut sources = vec![source(120.0, 100.0), source(90.0, 100.0)];
        let mix = Mix::new(&mut sources);
        (mix, sources)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::mix;
    use super::*;

    #[test]
    fn a_new_mix_plays_both_songs_from_their_first_bar() {
        let (m, s) = mix();
        assert_eq!((m.bpm, m.rows.len(), s[0].fold, s[1].fold), (120.0, 3, 1.0, 1.0));
        assert_eq!(m.rows.iter().map(|r| r.lane).collect::<Vec<_>>(), [Route::Green, Route::Blue, Route::Red]);
        // 0.5 s is one beat of song A at 120 BPM, and three quarters of a beat of song B.
        assert_eq!((m.rows[0].clips[0].at, m.rows[1].clips[0].at), (-480, -360));
        assert_eq!(m.tempo().offset, 0.5);
        assert!((m.length() - 100.0).abs() < 0.002, "{}", m.length());
        // 99.5 s at 90 BPM, played at 120.
        assert_eq!(m.rows[1].clips[0].end(), (99.5 / 60.0 * 90.0 * 480.0) as Tick);
        assert!(m.uses(Route::Green) && !m.uses(Route::Red));
    }

    #[test]
    fn every_id_is_different_and_stays() {
        let (mut m, _) = mix();
        let before = m.clone();
        m.number();
        assert_eq!(m, before);
        let copy = m.rows[0].clips[0].clone();
        m.rows[0].clips.push(copy);
        m.number();
        let mut ids: Vec<u32> = m.rows.iter().map(|r| r.id).chain(m.clips().map(|c| c.id)).collect();
        assert_eq!(m.rows[0].clips[0].id, before.rows[0].clips[0].id);
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn solo_and_mute() {
        let (mut m, _) = mix();
        let heard = |m: &Mix| m.rows.iter().map(|r| m.heard(r)).collect::<Vec<_>>();
        assert_eq!(heard(&m), [true; 3]);
        m.rows[1].solo = true;
        assert_eq!(heard(&m), [false, true, false]);
        m.rows[1].mute = true;
        assert_eq!(heard(&m), [false; 3]);
    }

    #[test]
    fn nonsense_is_dropped() {
        let (mut m, _) = mix();
        let good = m.clone();
        m.bpm = f64::NAN;
        m.rows[0].gain = f32::INFINITY;
        m.rows[1].clips.push(Clip::new(Sound::Sample(3), 0, 480, 0));
        m.rows[1].clips[0].gain = f32::NAN;
        m.keep_loadable(Some(&good), 2);
        assert_eq!(m, good);
    }

    #[test]
    fn a_mix_survives_being_saved() {
        let (mut m, _) = mix();
        m.rows[0].volume.set(480, 0.5);
        m.rows[0].clips[0].repeat = Some(960);
        set_fader(&mut m.auto, 480, djc_core::FaderPos::Left);
        // Without cuts nothing is written, as in older projects.
        assert!(!serde_json::to_string(&m).unwrap().contains("\"start\""));
        m.start = Some(BAR);
        let text = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Mix>(&text).unwrap(), m);
    }
}
