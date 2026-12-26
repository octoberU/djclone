//! The song editor's project: editing, undo and saving. No window or sound.
//!
//! `project.json` is the editor's own file. Saving also writes `song.json` and the charts, which is all the game reads.
//! See `docs/architecture.md`.

mod create;
mod document;
mod files;
mod list;
pub mod mix;
pub mod moves;
pub mod notes;
mod problems;
mod project;
#[cfg(test)]
mod testing;

pub use create::{NewSong, NewSource};
pub use document::{Document, Saved};
pub use files::inside;
pub use list::{Entry, list};
pub use problems::Problem;
pub use project::{KEYS, PROJECT_VERSION, Project, Sheet, Source, Timed, Vocals};

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    Song(#[from] djc_song::SongError),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error(
        "{path}: made by a newer version of the editor (project version {version}, this one reads up to {PROJECT_VERSION})"
    )]
    Newer { path: PathBuf, version: u32 },
    #[error("{path}: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error("{0}: there is no song in this folder")]
    Nothing(PathBuf),
    /// A [`NewSong`] that cannot be created.
    #[error("{0}")]
    New(String),
}

impl EditError {
    pub(crate) fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io { path, source }
    }
}
