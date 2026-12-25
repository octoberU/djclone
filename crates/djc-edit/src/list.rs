use crate::files::{self, PROJECT, Published, SONG};
use crate::{Document, EditError};
use djc_song::{Library, Song, SongFile, find, read_json};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub dir: PathBuf,
    pub title: String,
    pub artist: String,
    /// The published version is playable.
    pub playable: bool,
    /// Why it cannot be opened, if so.
    pub problem: Option<String>,
    pub bpm: f64,
    /// Seconds.
    pub length: f64,
    /// Set for songs in zip files, which are unpacked when opened.
    packed: Option<Song>,
}

impl Entry {
    /// Opens the song. One from a zip file is first unpacked into a folder in `songs`, which the library prefers over
    /// the zip.
    pub fn open(&self, songs: &Path) -> Result<Document, EditError> {
        let Some(song) = &self.packed else { return Document::open(&self.dir) };
        let name: String =
            song.id.chars().map(|c| if c.is_control() || "<>:\"|?*\\/".contains(c) { '_' } else { c }).collect();
        let name = name.trim_matches(['.', ' ']);
        let name = if name.is_empty() { "song" } else { name };
        let dir = std::iter::once(name.to_owned())
            .chain((2..).map(|i| format!("{name}-{i}")))
            .map(|n| songs.join(n))
            .find(|d| !d.exists())
            .expect("there are endless names");
        let opened = song
            .unpack(&dir)
            .map_err(|source| EditError::Io { path: dir.clone(), source })
            .and_then(|_| Document::open(&dir));
        if opened.is_err() {
            // The folder would hide the zip.
            _ = std::fs::remove_dir_all(&dir);
        }
        opened
    }

    pub fn zip(&self) -> Option<&Path> {
        self.packed.as_ref()?.zip()
    }
}

/// All songs and unfinished projects, sorted by title. Folders that fail to load are listed with `problem` set.
pub fn list(songs: &Path) -> Vec<Entry> {
    let (dirs, _) = match find(songs, &|d| d.join(PROJECT).exists() || d.join(SONG).exists()) {
        Ok(found) => found,
        Err(e) => {
            log::warn!("{e}");
            return vec![];
        }
    };
    let mut list: Vec<Entry> = dirs.into_iter().map(entry).collect();
    // A folder takes precedence over a zip file with the same id.
    let zipped = Library::scan(songs)
        .songs
        .into_iter()
        .filter(|s| s.zip().is_some() && !list.iter().any(|e| e.id.eq_ignore_ascii_case(&s.id)));
    let zipped: Vec<Entry> = zipped.map(packed).collect();
    list.extend(zipped);
    list.sort_by_key(|e| (e.title.to_lowercase(), e.id.clone()));
    list
}

fn packed(song: Song) -> Entry {
    let f = &song.file;
    Entry {
        id: song.id.clone(),
        dir: song.dir.clone(),
        title: f.title(),
        artist: f.artist(),
        playable: true,
        problem: None,
        bpm: f.tempo.changes.first().map_or(0.0, |c| c.bpm),
        length: f.length,
        packed: Some(song),
    }
}

fn entry(dir: PathBuf) -> Entry {
    let published = Published::read(&dir);
    let playable = matches!(&published, Ok(Some(p)) if p.playable());
    let (song, problem) = match files::load(&dir, published) {
        Ok(loaded) => (Some(loaded.project.song), None),
        // Still show the title if song.json is readable.
        Err(e) => (read_json::<SongFile>(&dir.join(SONG)).ok(), Some(e.to_string())),
    };
    let id = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let named = song.as_ref().filter(|s| !s.title.is_empty() || s.tracks.iter().any(|t| !t.title.is_empty()));
    Entry {
        title: named.map_or_else(|| id.clone(), |s| s.title()),
        artist: song.as_ref().map_or_else(String::new, |s| s.artist()),
        playable,
        problem,
        bpm: song.as_ref().and_then(|s| s.tempo.changes.first()).map_or(0.0, |c| c.bpm),
        length: song.as_ref().map_or(0.0, |s| s.length),
        id,
        dir,
        packed: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    use crate::testing::{Temp, new_song, write_song};

    #[test]
    fn broken_folders_do_not_hide_the_rest() {
        let t = Temp::new("list");
        assert!(list(&t.songs()).is_empty());
        write_song(&t.songs().join("published"));
        Document::create(&t.songs(), new_song(&t, &["a draft"])).unwrap();
        for (dir, file, text) in [
            ("z-bad-song", SONG, "{"),
            ("z-bad-project", PROJECT, "[]"),
            ("z-newer", PROJECT, r#"{"version": 99}"#),
            ("z-not-a-song", "notes.txt", "hi"),
        ] {
            std::fs::create_dir(t.songs().join(dir)).unwrap();
            std::fs::write(t.songs().join(dir).join(file), text).unwrap();
        }
        write_song(&t.songs().join("z-bad-chart"));
        std::fs::write(t.songs().join("z-bad-chart/hard.json"), "oops").unwrap();

        let all = list(&t.songs());
        let rows: Vec<_> =
            all.iter().map(|e| (e.id.as_str(), e.title.as_str(), e.playable, e.problem.is_some())).collect();
        assert_eq!(
            rows,
            [
                ("a-draft", "a draft", false, false),
                ("published", "One vs Two", true, false),
                ("z-bad-chart", "One vs Two", false, true),
                ("z-bad-project", "z-bad-project", false, true),
                ("z-bad-song", "z-bad-song", false, true),
                ("z-newer", "z-newer", false, true),
            ]
        );
        assert_eq!((all[1].artist.as_str(), all[1].bpm, all[1].length), ("Ann / Bob", 120.0, 100.0));
        assert!(all[5].problem.as_ref().unwrap().contains("newer version"));
    }
    #[test]
    fn songs_in_folders_and_zip_files_are_listed() {
        let t = Temp::new("zipped");
        let made = t.songs().join("sorted/deeper/one");
        write_song(&made);
        // A name that leads out of the folder, one that Windows does not allow, and a harmless one.
        let mut zip = djc_song::Packer::create(&t.songs().join("pack.zip")).unwrap();
        for folder in ["..", "a:b", "two"] {
            for file in std::fs::read_dir(&made).unwrap().flatten() {
                zip.add(
                    &format!("{folder}/{}", file.file_name().to_string_lossy()),
                    &std::fs::read(file.path()).unwrap(),
                    true,
                )
                .unwrap();
            }
        }
        zip.finish().unwrap();
        std::fs::write(t.songs().join("half a download.zip"), "PK").unwrap();
        let all = list(&t.songs());
        assert_eq!(
            all.iter().map(|e| (e.id.as_str(), e.zip().is_some())).collect::<Vec<_>>(),
            [("..", true), ("a:b", true), ("one", false), ("two", true)]
        );
        let opened: Vec<_> =
            all.iter().filter(|e| e.zip().is_some()).map(|e| e.open(&t.songs()).unwrap().dir().to_path_buf()).collect();
        assert_eq!(opened, ["song", "a_b", "two"].map(|n| t.songs().join(n)));
    }
}
