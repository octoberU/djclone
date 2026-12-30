use crate::{Archive, SongError, parse};
use djc_core::{Chart, Compiled, Difficulty, Lane, TempoMap};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub const SONG_VERSION: u32 = 1;
/// Seconds. Longer songs are refused, so that a broken file cannot use up all memory.
pub const MAX_LENGTH: f64 = 7200.0;
/// Bytes, for files in a zip.
const MAX_JSON: u64 = 16 << 20;

/// One of the songs in the mix, as credited to the player.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub title: String,
    pub artist: String,
    /// Where it came from, for the credits.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
}

/// Audio files, relative to the song folder. All of them start at the same time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stems {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub green: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub red: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backing: Option<String>,
}

impl Stems {
    /// Green, red, blue, backing.
    pub fn list(&self) -> [Option<&str>; 4] {
        [&self.green, &self.red, &self.blue, &self.backing].map(|s| s.as_deref())
    }
    pub fn set(&mut self, lane: Option<Lane>, file: String) {
        *match lane {
            Some(Lane::Green) => &mut self.green,
            Some(Lane::Red) => &mut self.red,
            Some(Lane::Blue) => &mut self.blue,
            None => &mut self.backing,
        } = Some(file);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartRef {
    pub file: String,
    /// Shown difficulty, meant to be 1 to 10. Not checked.
    pub level: u8,
}

/// `song.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SongFile {
    pub version: u32,
    /// Defaults to "first vs second".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub tracks: Vec<Track>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub charter: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub genre: String,
    pub tempo: TempoMap,
    pub audio: Stems,
    /// Playback volume, to match loudness between songs. 0 to 4.
    #[serde(default = "one")]
    pub gain: f32,
    /// Where the song-select preview starts, in seconds.
    #[serde(default)]
    pub preview: f64,
    /// Seconds, only for display.
    #[serde(default)]
    pub length: f64,
    pub charts: BTreeMap<Difficulty, ChartRef>,
}

fn one() -> f32 {
    1.0
}

impl SongFile {
    pub fn title(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.tracks.iter().map(|t| t.title.as_str()).collect::<Vec<_>>().join(" vs ")
    }
    pub fn artist(&self) -> String {
        let mut names: Vec<&str> = self.tracks.iter().map(|t| t.artist.as_str()).filter(|a| !a.is_empty()).collect();
        names.dedup();
        names.join(" / ")
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != SONG_VERSION {
            return Err(format!("song version {} is not supported (expected {SONG_VERSION})", self.version));
        }
        if self.tracks.is_empty() {
            return Err("at least one track must be credited".into());
        }
        if self.charts.is_empty() {
            return Err("song has no charts".into());
        }
        if self.audio.list().iter().all(Option::is_none) {
            return Err("song has no audio".into());
        }
        if !(self.gain.is_finite() && (0.0..=4.0).contains(&self.gain))
            || !self.preview.is_finite()
            || !(0.0..=MAX_LENGTH).contains(&self.length)
        {
            return Err("gain, preview and length must be sensible numbers".into());
        }
        self.tempo.validate()?;
        // Songs come from strangers: they must not name files outside their own folder.
        let files = self.audio.list().into_iter().flatten().chain(self.charts.values().map(|c| c.file.as_str()));
        for f in files {
            if !stays_inside(f) {
                return Err(format!("\"{f}\" is not a path inside the song folder"));
            }
        }
        Ok(())
    }
}

/// Whether a file name from a song is in the folder of the song. The rules of Windows count everywhere, since songs are
/// passed on.
pub fn stays_inside(file: &str) -> bool {
    let normal = |f: &str| !f.is_empty() && Path::new(f).components().all(|c| matches!(c, Component::Normal(_)));
    let drive = file.as_bytes().get(1) == Some(&b':');
    normal(file) && normal(&file.replace('\\', "/")) && !drive
}

#[derive(Clone, Debug)]
pub enum Source {
    Disk(PathBuf),
    /// A bounded file inside a read-only disc image.
    Disc {
        iso: PathBuf,
        name: String,
        offset: u64,
        size: u64,
    },
    /// The name inside a zip file.
    Packed(Arc<Archive>, String),
}

impl Source {
    pub fn read(&self) -> std::io::Result<Vec<u8>> {
        match self {
            Source::Disc { iso, offset, size, .. } => {
                use std::io::{Read, Seek, SeekFrom};
                if *size > 96 << 20 {
                    return Err(std::io::Error::other("disc file too large"));
                }
                let mut f = std::fs::File::open(iso)?;
                f.seek(SeekFrom::Start(*offset))?;
                let mut bytes = vec![0; *size as usize];
                f.read_exact(&mut bytes)?;
                Ok(bytes)
            }
            Source::Disk(path) => std::fs::read(path),
            Source::Packed(archive, name) => archive.read(name),
        }
    }

    pub fn exists(&self) -> bool {
        match self {
            Source::Disc { iso, offset, size, .. } => {
                iso.metadata().is_ok_and(|m| offset.saturating_add(*size) <= m.len())
            }
            Source::Disk(path) => path.is_file(),
            Source::Packed(archive, name) => archive.has(name),
        }
    }

    /// Only for messages and the file extension. It does not exist for a packed file.
    pub fn path(&self) -> PathBuf {
        match self {
            Source::Disc { iso, name, .. } => iso.join(name),
            Source::Disk(path) => path.clone(),
            Source::Packed(archive, name) => archive.path().join(name),
        }
    }
}

/// A song with a valid `song.json`. Charts and audio load on demand.
#[derive(Clone, Debug)]
pub struct Song {
    /// Key on the scoreboard. The folder name, unless the library had to make it longer to be unique.
    pub id: String,
    /// For a song in a zip file this is only a name for messages.
    pub dir: PathBuf,
    pub file: SongFile,
    storage: Storage,
}

#[derive(Clone, Debug)]
enum Storage {
    Folder,
    Zip(Arc<Archive>, String),
    Disc(Arc<crate::disc::Mix>),
}

impl Song {
    pub(crate) fn from_disc(id: String, dir: PathBuf, file: SongFile, mix: crate::disc::Mix) -> Self {
        Self { id, dir, file, storage: Storage::Disc(Arc::new(mix)) }
    }

    pub(crate) fn disc(&self) -> Option<&crate::disc::Mix> {
        match &self.storage {
            Storage::Disc(mix) => Some(mix),
            _ => None,
        }
    }

    pub fn on_disc(&self) -> bool {
        self.disc().is_some()
    }

    pub fn open(dir: &Path) -> Result<Self, SongError> {
        let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Self::load(id, dir.into(), Storage::Folder)
    }

    /// All songs in a zip file: every folder in it with a `song.json`, or its top level.
    pub fn packed(archive: &Arc<Archive>) -> Vec<Result<Self, SongError>> {
        let whole = archive.path();
        let found: Vec<_> = archive
            .names()
            .filter_map(|n| {
                let end = n.len().checked_sub("song.json".len())?;
                let inside = n.get(..end).filter(|_| n[end..].eq_ignore_ascii_case("song.json"))?;
                (inside.is_empty() || inside.ends_with('/')).then(|| inside.to_owned())
            })
            .map(|inside| {
                let name = inside.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty());
                let id = name
                    .map_or_else(|| whole.file_stem().unwrap_or_default().to_string_lossy().into_owned(), Into::into);
                Self::load(id, whole.join(&inside), Storage::Zip(archive.clone(), inside))
            })
            .collect();
        if found.is_empty() { vec![Err(SongError::invalid(whole, "there is no song in this zip file"))] } else { found }
    }

    fn load(id: String, dir: PathBuf, storage: Storage) -> Result<Self, SongError> {
        let file = SongFile {
            version: 0,
            title: String::new(),
            tracks: vec![],
            charter: String::new(),
            genre: String::new(),
            tempo: TempoMap::constant(120.0, 0.0),
            audio: Stems::default(),
            gain: 1.0,
            preview: 0.0,
            length: 0.0,
            charts: BTreeMap::new(),
        };
        let mut song = Self { id, dir, file, storage };
        song.file = song.json("song.json")?;
        song.file.validate().map_err(|m| SongError::invalid(&song.source("song.json").path(), m))?;
        Ok(song)
    }

    /// `name` is relative to the song folder, as in `song.json`.
    pub fn source(&self, name: &str) -> Source {
        match &self.storage {
            Storage::Disc(mix) => mix.files.get(name).cloned().unwrap_or_else(|| Source::Disk(self.dir.join(name))),
            Storage::Zip(archive, inside) => Source::Packed(archive.clone(), format!("{inside}{name}")),
            Storage::Folder => Source::Disk(self.dir.join(name)),
        }
    }

    fn json<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T, SongError> {
        let source = self.source(name);
        let path = source.path();
        let bytes = match &source {
            Source::Packed(archive, name) => archive.read_up_to(name, MAX_JSON),
            _ => source.read(),
        };
        let bytes = bytes.map_err(|source| SongError::Io { path: path.clone(), source })?;
        parse(&path, &bytes)
    }

    pub fn zip(&self) -> Option<&Path> {
        match &self.storage {
            Storage::Zip(a, _) => Some(a.path()),
            _ => None,
        }
    }

    /// Copies the files the game needs into a new folder, for editing. Removes the folder again if that fails.
    pub fn unpack(&self, to: &Path) -> std::io::Result<()> {
        if matches!(self.storage, Storage::Disc(_)) {
            return Err(std::io::Error::other("disc mixes are read-only"));
        }
        std::fs::create_dir(to)?;
        let charts = self.file.charts.values().map(|c| c.file.as_str());
        let files = self.file.audio.list().into_iter().flatten().chain(charts).chain(["song.json"]);
        let copy = |name: &str| {
            // `validate` made sure that no name leads out of the folder.
            let path = to.join(name);
            std::fs::create_dir_all(path.parent().unwrap_or(to))?;
            std::fs::write(path, self.source(name).read()?)
        };
        files.into_iter().try_for_each(copy).inspect_err(|_| _ = std::fs::remove_dir_all(to))
    }

    pub fn chart(&self, difficulty: Difficulty) -> Result<Chart, SongError> {
        let r = self
            .file
            .charts
            .get(&difficulty)
            .ok_or_else(|| SongError::invalid(&self.dir, format!("no {} chart", difficulty.name())))?;
        let chart: Chart = match &self.storage {
            Storage::Disc(mix) => mix.chart(&r.file).map_err(|e| SongError::invalid(&self.dir, e.to_string()))?.0,
            _ => self.json(&r.file)?,
        };
        chart.validate().map_err(|m| SongError::invalid(&self.source(&r.file).path(), m))?;
        Ok(chart)
    }

    pub fn compiled(&self, difficulty: Difficulty) -> Result<(Compiled, u64), SongError> {
        let chart = self.chart(difficulty)?;
        let compiled = chart.compile(&self.file.tempo).map_err(|m| SongError::invalid(&self.dir, m))?;
        Ok((compiled, crate::fingerprint(&chart)))
    }

    /// Green, red, blue, backing.
    pub fn stems(&self) -> [Option<Source>; 4] {
        self.file.audio.list().map(|s| s.map(|f| self.source(f)))
    }
}
