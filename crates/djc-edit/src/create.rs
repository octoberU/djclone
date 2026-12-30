use crate::files::{PROJECT, Stored};
use crate::{EditError, PROJECT_VERSION, Project, Sheet, Source, Timed};
use djc_core::{Difficulty, TempoMap};
use djc_song::{SONG_VERSION, SongFile, Stems, Track, write_json};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct NewSource {
    pub audio: PathBuf,
    pub title: String,
    pub artist: String,
    pub tempo: TempoMap,
    /// Seconds.
    pub length: f64,
    pub timed: Timed,
    /// Stretches where beat tracking was unreliable, as (from, to) in seconds.
    pub unsure: Vec<(f64, f64)>,
}

pub struct NewSong {
    /// One or two.
    pub sources: Vec<NewSource>,
    pub charter: String,
}

/// Creates the song folder and returns its path.
pub(crate) fn create(songs: &Path, new: NewSong) -> Result<PathBuf, EditError> {
    if !(1..=2).contains(&new.sources.len()) {
        return Err(EditError::New("A mix needs one or two songs".into()));
    }
    for s in &new.sources {
        s.tempo.validate().map_err(|e| EditError::New(format!("{}: {e}", s.audio.display())))?;
        if !s.audio.is_file() {
            return Err(EditError::New(format!("{} is not a file", s.audio.display())));
        }
    }
    let titles: Vec<&str> = new.sources.iter().map(|s| s.title.as_str()).collect();
    let dir = unique_folder(songs, &slug(&titles))?;
    fill(&dir, new).inspect_err(|_| {
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            log::warn!("{}: {e}", dir.display());
        }
    })?;
    Ok(dir)
}

fn fill(dir: &Path, new: NewSong) -> Result<(), EditError> {
    let folder = dir.join("sources");
    std::fs::create_dir(&folder).map_err(EditError::io(&folder))?;
    let mut sources = vec![];
    for (new, name) in new.sources.into_iter().zip(["a", "b"]) {
        let ext: String = new
            .audio
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        let file = if ext.is_empty() { format!("sources/{name}") } else { format!("sources/{name}.{ext}") };
        std::fs::copy(&new.audio, dir.join(&file)).map_err(EditError::io(&new.audio))?;
        let length = if new.length.is_finite() { new.length } else { 0.0 };
        sources.push(Source {
            title: new.title,
            artist: new.artist,
            timed: new.timed,
            unsure: new.unsure,
            ..Source::new(file, new.tempo, length)
        });
    }
    let first = &sources[0];
    let song = SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks: sources
            .iter()
            .map(|s| Track { title: s.title.clone(), artist: s.artist.clone(), ..Default::default() })
            .collect(),
        charter: new.charter,
        genre: String::new(),
        tempo: first.tempo.clone(),
        audio: Stems::default(),
        gain: 1.0,
        preview: 0.0,
        length: first.length,
        charts: BTreeMap::new(),
    };
    let charts = BTreeMap::from([(Difficulty::Expert, Sheet { level: 5, chart: Default::default() })]);
    let mut project = Project { version: PROJECT_VERSION, sources, song, charts, mix: None };
    project.upgrade();
    Ok(write_json(&dir.join(PROJECT), &Stored { project, saves: 0, published: None, pending: false })?)
}

fn unique_folder(songs: &Path, name: &str) -> Result<PathBuf, EditError> {
    std::fs::create_dir_all(songs).map_err(EditError::io(songs))?;
    let mut dir = songs.join(name);
    for i in 2.. {
        // create_dir fails if the folder exists, so an existing song is never written into.
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => dir = songs.join(format!("{name}-{i}")),
            Err(e) => return Err(EditError::io(dir)(e)),
            Ok(()) => break,
        }
    }
    Ok(dir)
}

/// Folder name from the song titles: lower case ASCII letters, digits and dashes.
fn slug(titles: &[&str]) -> String {
    let words = |title: &&str| {
        let mut out = String::new();
        for c in title.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
            } else if !c.is_alphanumeric() && !matches!(c, '\'' | '’') && !out.is_empty() && !out.ends_with('-') {
                out.push('-');
            }
        }
        out.truncate(32);
        out.trim_end_matches('-').to_string()
    };
    let slug = titles.iter().map(words).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-vs-");
    // Reserved device names on Windows.
    let device = matches!(slug.as_str(), "con" | "prn" | "aux" | "nul")
        || (slug.len() == 4
            && (slug.starts_with("com") || slug.starts_with("lpt"))
            && slug.ends_with(|c: char| c.is_ascii_digit()));
    match slug.as_str() {
        "" => "mix".into(),
        _ if device => format!("mix-{slug}"),
        _ => slug,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use crate::project::TWO_SONGS_GAIN;
    use crate::testing::{Temp, new_song};

    #[test]
    fn slugs_are_safe() {
        for (titles, want) in [
            (&["Night Bus", "Paper Lanterns"][..], "night-bus-vs-paper-lanterns"),
            (&["Don't Stop (Radio Edit)!"], "dont-stop-radio-edit"),
            (&["../.."], "mix"),
            (&["..\\..\\Windows"], "windows"),
            (&["C:\\"], "c"),
            (&["CON"], "mix-con"),
            (&["nul."], "mix-nul"),
            (&["COM1"], "mix-com1"),
            (&["comb"], "comb"),
            (&["パステルハウス"], "mix"),
            (&["パステルハウス", "Swing Swing"], "swing-swing"),
            (&["", ""], "mix"),
        ] {
            assert_eq!(slug(titles), want, "{titles:?}");
        }
        assert!(slug(&["long title ".repeat(50).as_str(), "x"]).len() < 45);
    }

    #[test]
    fn a_new_song_is_a_draft_with_its_own_copies() {
        let t = Temp::new("create");
        let doc = Document::create(&t.songs(), new_song(&t, &["Night Bus", "Paper Lanterns"])).unwrap();
        assert_eq!(doc.id(), "night-bus-vs-paper-lanterns");
        assert!(!doc.dirty() && !doc.recovered());
        assert_eq!(std::fs::read(doc.dir().join("sources/b.mp3")).unwrap(), b"Paper Lanterns");
        assert!(doc.dir().join(PROJECT).exists() && !doc.dir().join("song.json").exists());
        assert_eq!(doc.stem_paths(), [Some(doc.dir().join("green.wav")), None, Some(doc.dir().join("blue.wav")), None]);
        let p = doc.project();
        assert_eq!(
            (p.song.title.as_str(), p.song.gain, p.song.length.round(), p.song.tracks[1].title.as_str()),
            ("", TWO_SONGS_GAIN, 100.0, "Paper Lanterns")
        );
        assert_eq!((p.charts.len(), p.charts[&Difficulty::Expert].level), (1, 5));
        assert_eq!(Document::open(doc.dir()).unwrap().project(), p);
    }

    #[test]
    fn names_never_collide() {
        let t = Temp::new("unique");
        let ids: Vec<String> = (0..3)
            .map(|_| Document::create(&t.songs(), new_song(&t, &["夏の三角形"])).unwrap().id().to_string())
            .collect();
        assert_eq!(ids, ["mix", "mix-2", "mix-3"]);
        assert_eq!(Document::open(&t.songs().join("mix-3")).unwrap().project().sources[0].title, "夏の三角形");
    }

    #[test]
    fn a_failed_copy_leaves_nothing_behind() {
        let t = Temp::new("half");
        Document::create(&t.songs(), new_song(&t, &["Same"])).unwrap();
        let dir = unique_folder(&t.songs(), "same").unwrap();
        assert!(dir.ends_with("same-2"));
        std::fs::remove_dir(&dir).unwrap();

        // A locked file passes is_file() and then fails to copy. Linux has no such locks, but a file in the kernel that
        // is only for writing.
        let mut new = new_song(&t, &["Same", "Locked"]);
        {
            #[cfg(windows)]
            let _lock = {
                use std::os::windows::fs::OpenOptionsExt;
                std::fs::OpenOptions::new().read(true).share_mode(0).open(&new.sources[1].audio).unwrap()
            };
            if cfg!(target_os = "linux") {
                new.sources[1].audio = "/proc/self/clear_refs".into();
            }
            assert!(matches!(Document::create(&t.songs(), new), Err(crate::EditError::Io { .. })));
        }
        let left: Vec<_> = std::fs::read_dir(t.songs()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["same"]);
        assert!(t.songs().join("same/sources/a.mp3").exists());
    }

    #[test]
    fn nonsense_is_refused_before_anything_is_made() {
        let t = Temp::new("refuse");
        assert!(Document::create(&t.songs(), new_song(&t, &[])).is_err());
        assert!(Document::create(&t.songs(), new_song(&t, &["1", "2", "3"])).is_err());
        let mut new = new_song(&t, &["x"]);
        new.sources[0].tempo = TempoMap::constant(0.0, 0.0);
        assert!(Document::create(&t.songs(), new).is_err());
        let mut new = new_song(&t, &["x"]);
        new.sources[0].audio = t.songs().join("missing.mp3");
        assert!(Document::create(&t.songs(), new).is_err());
        assert!(!t.songs().exists());
    }
}
