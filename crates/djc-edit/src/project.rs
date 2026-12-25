use crate::mix::{Mix, Route};
use djc_core::{Chart, Difficulty, Scale, TempoMap};
use djc_song::{SongFile, Stems};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Version 2 added the mix.
pub const PROJECT_VERSION: u32 = 2;

/// Where the timing of a recording comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Timed {
    /// Quick built-in estimate, replaced when the timing tool is done.
    #[default]
    Guess,
    Tool,
    /// Set by the user, never replaced automatically.
    Hand,
}

/// In which key the vocals of a song are sung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vocals {
    /// The same as the rest of the song.
    #[default]
    Own,
    /// Moved to fit the other song.
    Match,
    /// Moved by hand, in semitones.
    By(i32),
}

/// A recording used in the mix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// Inside the song folder, like "sources/a.mp3".
    pub file: String,
    pub title: String,
    pub artist: String,
    pub tempo: TempoMap,
    /// Seconds.
    pub length: f64,
    #[serde(default)]
    pub timed: Timed,
    /// Stretches where beat tracking was unreliable, as (from, to) in seconds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsure: Vec<(f64, f64)>,
    /// Beats of the mix per beat of this song, normally 0.5, 1 or 2.
    #[serde(default = "one")]
    pub fold: f64,
    /// Time-stretch without changing the pitch. Otherwise the pitch rises with the speed, like on a turntable.
    #[serde(default = "yes")]
    pub keep_pitch: bool,
    /// Pitch shift in semitones.
    #[serde(default)]
    pub key: i32,
    /// Moves only the vocals, on top of [`Self::key`].
    #[serde(default, skip_serializing_if = "Vocals::own")]
    pub vocals: Vocals,
    /// The notes of the recording, once they were needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Scale>,
    /// The mix has one row per stem of this song.
    #[serde(default)]
    pub stems: bool,
}

impl Vocals {
    fn own(&self) -> bool {
        *self == Vocals::Own
    }
}

fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}

/// Allowed range of [`Source::key`] and [`Vocals::By`], in semitones.
pub const KEYS: std::ops::RangeInclusive<i32> = -6..=6;

impl Source {
    pub fn new(file: impl Into<String>, tempo: TempoMap, length: f64) -> Self {
        Self {
            file: file.into(),
            title: String::new(),
            artist: String::new(),
            tempo,
            length,
            timed: Timed::Guess,
            unsure: vec![],
            fold: 1.0,
            keep_pitch: true,
            key: 0,
            vocals: Vocals::Own,
            scale: None,
            stems: false,
        }
    }
}

/// The chart of one difficulty. In an `Arc`, so that undo steps do not copy the notes.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sheet {
    /// 1 (gentle) to 10 (brutal).
    pub level: u8,
    #[serde(with = "shared")]
    pub chart: Arc<Chart>,
}

impl PartialEq for Sheet {
    /// Unchanged charts are the same allocation, which skips comparing their notes on every edit.
    fn eq(&self, other: &Self) -> bool {
        self.level == other.level && (Arc::ptr_eq(&self.chart, &other.chart) || self.chart == other.chart)
    }
}

/// Headroom for two songs at once, as each is normalized to the same loudness.
pub(crate) const TWO_SONGS_GAIN: f32 = 0.85;

/// Everything the editor can change. Undo steps are whole copies of this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    /// Empty for songs made without the editor.
    #[serde(default)]
    pub sources: Vec<Source>,
    /// Its own `charts` stays empty, [`Self::charts`] is used instead.
    pub song: SongFile,
    pub charts: BTreeMap<Difficulty, Sheet>,
    /// `None` for songs without recordings. Otherwise tempo, length and audio files of `song` are derived from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<Mix>,
}

impl Project {
    /// Reverts values that would make the saved project unreadable. JSON has no NaN or infinity, and a tempo map has to
    /// be valid.
    pub(crate) fn keep_loadable(&mut self, before: &Project) {
        self.version = PROJECT_VERSION;
        self.song.charts.clear();
        if self.song.tempo.validate().is_err() {
            self.song.tempo = before.song.tempo.clone();
        }
        if !self.song.gain.is_finite() {
            self.song.gain = before.song.gain;
        }
        for (now, old) in [(&mut self.song.preview, before.song.preview), (&mut self.song.length, before.song.length)] {
            if !now.is_finite() {
                *now = old;
            }
        }
        for source in &mut self.sources {
            let old = before.sources.iter().find(|s| s.file == source.file);
            if source.tempo.validate().is_err() {
                source.tempo = old.map_or_else(|| before.song.tempo.clone(), |s| s.tempo.clone());
            }
            if !source.length.is_finite() {
                source.length = old.map_or(0.0, |s| s.length);
            }
            if !(source.fold.is_finite() && (0.01..=100.0).contains(&source.fold)) {
                source.fold = old.map_or(1.0, |s| s.fold);
            }
            source.key = source.key.clamp(*KEYS.start(), *KEYS.end());
            if let Vocals::By(by) = &mut source.vocals {
                *by = (*by).clamp(*KEYS.start(), *KEYS.end());
            }
        }
        if let Some(mix) = &mut self.mix {
            mix.keep_loadable(before.mix.as_ref(), self.sources.len());
            let started = before.mix.as_ref().map_or(mix.start, |m| m.start) != mix.start;
            self.follow_mix();
            if started {
                // Time zero moved, so shift the preview to keep it on the same music, even if that is cut for now.
                self.song.preview += self.song.tempo.offset - before.song.tempo.offset;
            }
        }
    }

    /// Adds a mix to projects from version 1.
    pub(crate) fn upgrade(&mut self) {
        self.version = PROJECT_VERSION;
        if self.mix.is_none() && !self.sources.is_empty() {
            self.mix = Some(Mix::new(&mut self.sources));
            self.song.gain = if self.sources.len() > 1 { TWO_SONGS_GAIN } else { 1.0 };
            self.follow_mix();
        }
    }

    /// Derives tempo, length and audio files from the mix.
    fn follow_mix(&mut self) {
        let Some(mix) = &self.mix else { return };
        let mut audio = Stems::default();
        for (slot, lane) in
            [&mut audio.green, &mut audio.red, &mut audio.blue, &mut audio.backing].into_iter().zip(Route::ALL)
        {
            *slot = mix.uses(lane).then(|| lane.file().to_string());
        }
        (self.song.tempo, self.song.length, self.song.audio) = (mix.tempo(), mix.length(), audio);
    }
}

/// Serializes an `Arc<T>` like a plain `T`.
mod shared {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::sync::Arc;

    pub fn serialize<T: Serialize, S: Serializer>(value: &Arc<T>, s: S) -> Result<S::Ok, S::Error> {
        T::serialize(value, s)
    }
    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Arc<T>, D::Error> {
        T::deserialize(d).map(Arc::new)
    }
}
