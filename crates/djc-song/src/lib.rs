//! Songs on disk and the local scoreboard. The format is in `docs/song-format.md`.

mod archive;
mod disc;
mod library;
mod package;
mod replays;
mod scores;

pub use archive::{Archive, Packer};
pub use disc::SampleCue;
pub use library::{Library, find};
pub use package::{ChartRef, MAX_LENGTH, SONG_VERSION, Song, SongFile, Source, Stems, Track, stays_inside};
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
