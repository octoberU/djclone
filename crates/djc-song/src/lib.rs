//! Songs on disk and the local scoreboard. The format is in `docs/song-format.md`.

mod archive;
mod disc;
mod library;
mod package;
mod progress;
mod replays;
mod scores;

pub use archive::{Archive, Packer};
pub use disc::{Campaign, Club, PowerDeck, Recording, SampleCue, Set, SetKind};
pub use library::{Library, find};
pub use package::{ChartRef, MAX_LENGTH, SONG_VERSION, Song, SongFile, Source, Stems, Track, stays_inside};
pub use progress::Progress;
pub use scores::{Placement, ScoreBook, ScoreEntry, fingerprint};

use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum SongError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Json { path: PathBuf, source: serde_json::Error },
    #[error("{path}: {message}")]
    Invalid { path: PathBuf, message: String },
}

impl SongError {
    pub(crate) fn invalid(path: &Path, message: impl Into<String>) -> Self {
        Self::Invalid { path: path.into(), message: message.into() }
    }
}

pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, SongError> {
    parse(path, &std::fs::read(path).map_err(|source| SongError::Io { path: path.into(), source })?)
}

pub(crate) fn parse<T: serde::de::DeserializeOwned>(path: &Path, bytes: &[u8]) -> Result<T, SongError> {
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .map_err(|source| SongError::Json { path: path.into(), source })
}

/// Reads a file that the game keeps. A damaged one is renamed to `*.damaged-1.json`, and the result is empty.
pub(crate) fn read_or_set_aside<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T, SongError> {
    match read_json(path) {
        Err(e @ SongError::Json { .. }) => {
            let names = (1..).map(|i| path.with_extension(format!("damaged-{i}.json")));
            let aside = names.into_iter().find(|p| !p.exists()).expect("there are endless names");
            log::error!("{} is damaged ({e}); keeping it as {}", path.display(), aside.display());
            std::fs::rename(path, &aside).map_err(|source| SongError::Io { path: path.into(), source })?;
            Ok(T::default())
        }
        other => other,
    }
}

/// Writes to a temporary file and renames it, so a crash cannot leave half a file.
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), SongError> {
    let io = |source| SongError::Io { path: path.into(), source };
    let text = serde_json::to_string_pretty(value).map_err(|source| SongError::Json { path: path.into(), source })?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text).map_err(io)?;
    std::fs::rename(&temp, path).map_err(io)
}
