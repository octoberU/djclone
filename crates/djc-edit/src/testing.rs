use crate::files::Published;
use crate::{NewSong, NewSource, Project, Timed};
use djc_core::{Chart, Difficulty, Lane, Note, NoteKind, TempoMap, Tick};
use djc_song::{ChartRef, SONG_VERSION, SongFile, Stems, Track, write_json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Temporary folder, deleted on drop.
pub struct Temp(PathBuf);

impl Temp {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("djc-edit-{}-{name}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    pub fn songs(&self) -> PathBuf {
        self.0.join("songs")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn tap(tick: Tick, lane: Lane) -> Note {
    Note { tick, lane, kind: NoteKind::Tap }
}

pub fn song_file() -> SongFile {
    let track = |title: &str, artist: &str| Track {
        title: title.into(),
        artist: artist.into(),
        source: "https://example.com".into(),
        license: "CC BY".into(),
    };
    SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks: vec![track("One", "Ann"), track("Two", "Bob")],
        charter: "Cat".into(),
        genre: "House".into(),
        tempo: TempoMap::constant(120.0, 0.0),
        audio: Stems { green: Some("green.wav".into()), backing: Some("backing.wav".into()), ..Default::default() },
        gain: 0.8,
        preview: 23.6,
        length: 100.0,
        charts: BTreeMap::from([(Difficulty::Hard, ChartRef { file: "hard.json".into(), level: 6 })]),
    }
}

pub fn chart() -> Chart {
    Chart { notes: vec![tap(0, Lane::Green), tap(480, Lane::Red)], ..Default::default() }
}

/// A playable project with one Hard chart, 100 seconds at 120 BPM.
pub fn project() -> Project {
    Published { song: song_file(), charts: BTreeMap::from([(Difficulty::Hard, Arc::new(chart()))]) }.into_project(None)
}

/// A song without a `project.json`.
pub fn write_song(dir: &Path) {
    write_json(&dir.join("hard.json"), &chart()).unwrap();
    write_json(&dir.join("song.json"), &song_file()).unwrap();
    for f in ["green.wav", "backing.wav"] {
        std::fs::write(dir.join(f), "sound").unwrap();
    }
}

pub fn new_song(t: &Temp, titles: &[&str]) -> NewSong {
    let source = |(i, title): (usize, &&str)| {
        let audio = t.0.join(format!("recording {i}.MP3"));
        std::fs::write(&audio, title).unwrap();
        NewSource {
            audio,
            title: title.to_string(),
            artist: "Someone".into(),
            tempo: TempoMap::constant(120.0, 0.25),
            length: 100.0,
            timed: Timed::Guess,
            unsure: vec![],
        }
    };
    NewSong { sources: titles.iter().enumerate().map(source).collect(), charter: "Cat".into() }
}
