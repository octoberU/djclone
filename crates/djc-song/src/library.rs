use crate::{Archive, Song, SongError};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Library {
    pub songs: Vec<Song>,
    /// Songs that failed to load.
    pub errors: Vec<SongError>,
    /// Those of the discs that were found.
    pub campaigns: Vec<crate::Campaign>,
}

/// Levels of subfolders to search.
const DEEPEST: usize = 6;

/// Song folders and zip files under a folder, down to `DEEPEST`. Does not look inside folders that `is_song` accepts.
pub fn find(dir: &Path, is_song: &dyn Fn(&Path) -> bool) -> Result<(Vec<PathBuf>, Vec<PathBuf>), SongError> {
    fn walk(
        dir: &Path,
        deep: usize,
        is_song: &dyn Fn(&Path) -> bool,
        found: &mut (Vec<PathBuf>, Vec<PathBuf>),
    ) -> std::io::Result<()> {
        let mut all: Vec<PathBuf> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).collect();
        all.sort();
        for path in all {
            if path.is_dir() {
                if is_song(&path) {
                    found.0.push(path);
                } else if deep < DEEPEST
                    && let Err(e) = walk(&path, deep + 1, is_song, found)
                {
                    log::warn!("{}: {e}", path.display());
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                found.1.push(path);
            }
        }
        Ok(())
    }
    let mut found = Default::default();
    walk(dir, 0, is_song, &mut found).map_err(|source| SongError::Io { path: dir.into(), source })?;
    Ok(found)
}

impl Library {
    /// Loads all song folders and zip files under a folder. A zip file can hold several songs.
    pub fn scan(dir: &Path) -> Self {
        let mut lib = Self::default();
        let (folders, zips) = match find(dir, &|d| d.join("song.json").is_file()) {
            Ok(found) => found,
            Err(e) => {
                lib.errors.push(e);
                return lib;
            }
        };
        let mut known: HashMap<String, usize> = HashMap::new();
        for path in folders {
            match Song::open(&path) {
                Ok(mut s) => {
                    if known.contains_key(&s.id.to_lowercase()) {
                        // Same folder name in two places.
                        s.id = path.strip_prefix(dir).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                    }
                    known.insert(s.id.to_lowercase(), lib.songs.len());
                    lib.songs.push(s);
                }
                Err(e) => lib.fail(e),
            }
        }
        let unpacked = lib.songs.len();
        for path in zips {
            let songs = match Archive::open(&path) {
                Ok(a) => Song::packed(&Arc::new(a)),
                Err(source) => vec![Err(SongError::Io { path: path.clone(), source })],
            };
            for song in songs {
                let mut s = match song {
                    Ok(s) => s,
                    Err(e) => {
                        lib.fail(e);
                        continue;
                    }
                };
                if let Some(&i) = known.get(&s.id.to_lowercase()) {
                    // A folder wins over a zip file with the same name, since it may have been edited. Also skip second
                    // copies of a zip file.
                    if i < unpacked || lib.songs[i].file == s.file {
                        continue;
                    }
                    s.id = format!("{}/{}", path.file_stem().unwrap_or_default().to_string_lossy(), s.id);
                }
                known.insert(s.id.to_lowercase(), lib.songs.len());
                lib.songs.push(s);
            }
        }
        lib.songs.sort_by_key(|s| (s.file.title().to_lowercase(), s.id.clone()));
        lib
    }

    fn fail(&mut self, e: SongError) {
        log::warn!("skipping song: {e}");
        self.errors.push(e);
    }
}
