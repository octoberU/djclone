//! Files of a song folder, and which of `project.json` and `song.json` is newer when it is opened.

use crate::{EditError, PROJECT_VERSION, Project, Sheet};
use djc_core::chart::CHART_VERSION;
use djc_core::{Chart, Difficulty};
use djc_song::{ChartRef, MAX_LENGTH, Song, SongError, SongFile, fingerprint, read_json, write_json};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub const SONG: &str = "song.json";
pub const PROJECT: &str = "project.json";
pub const AUTOSAVE: &str = "autosave.json";
pub const BACKUPS: &str = "backups";
const KEEP_BACKUPS: usize = 5;

/// `project.json`, `autosave.json` and the backups.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Stored {
    #[serde(flatten)]
    pub project: Project,
    /// Save counter. An autosave with a lower number is older than the project.
    #[serde(default)]
    pub saves: u64,
    /// Fingerprint of the `song.json` and charts this project is based on. A different one on disk means that they were
    /// changed outside the editor.
    #[serde(default)]
    pub published: Option<u64>,
    /// `song.json` and the charts may be older than this file, because publishing was interrupted or this is a backup.
    /// This file wins then.
    #[serde(default)]
    pub pending: bool,
}

impl Stored {
    pub fn read(path: &Path) -> Result<Self, EditError> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let read = read_json::<Self>(path);
        // A newer project may fail to parse, so the version is read on its own.
        let version = match &read {
            Ok(s) => s.project.version,
            Err(_) => read_json::<Version>(path).map_or(PROJECT_VERSION, |v| v.version),
        };
        if version > PROJECT_VERSION {
            return Err(EditError::Newer { path: path.into(), version });
        }
        let mut stored = read?;
        let invalid = |message| EditError::Invalid { path: path.into(), message };
        let project = &mut stored.project;
        project.song.charts.clear();
        let folds = project.sources.iter().all(|s| (0.01..=100.0).contains(&s.fold));
        if !folds || project.mix.as_ref().is_some_and(|m| !(20.0..=400.0).contains(&m.bpm)) {
            return Err(invalid("the tempo of the mix is out of range".into()));
        }
        if !(0.0..=MAX_LENGTH).contains(&project.song.length) {
            return Err(invalid("the length is out of range".into()));
        }
        for tempo in project.sources.iter().map(|s| &s.tempo).chain([&project.song.tempo]) {
            tempo.validate().map_err(invalid)?;
        }
        // Drafts may be saved with other chart mistakes, so those must load. `Project::problems` reports them.
        if let Some(sheet) = project.charts.values().find(|s| s.chart.version != CHART_VERSION) {
            return Err(invalid(format!(
                "chart version {} is not supported (expected {CHART_VERSION})",
                sheet.chart.version
            )));
        }
        project.upgrade();
        let before = project.clone();
        project.keep_loadable(&before);
        Ok(stored)
    }
}

/// `song.json` and its charts.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub song: SongFile,
    pub charts: BTreeMap<Difficulty, Arc<Chart>>,
}

impl Published {
    /// `None` when the folder has no `song.json`.
    pub fn read(dir: &Path) -> Result<Option<Self>, SongError> {
        if !dir.join(SONG).exists() {
            return Ok(None);
        }
        let song = Song::open(dir)?.file;
        let mut charts = BTreeMap::new();
        for (&difficulty, r) in &song.charts {
            let path = dir.join(&r.file);
            let chart: Chart = read_json(&path)?;
            chart.check().map_err(|message| SongError::Invalid { path, message })?;
            charts.insert(difficulty, Arc::new(chart));
        }
        Ok(Some(Self { song, charts }))
    }

    /// The song as the game gets it. Charts keep their file names from `old`.
    pub fn of(project: &Project, old: Option<&Self>) -> Self {
        let mut song = project.song.clone();
        song.charts.clear();
        if project.mix.as_ref().is_some_and(|m| m.start.is_some() || m.end.is_some())
            && !(0.0..song.length).contains(&song.preview)
        {
            // The preview is in a part that was cut.
            song.preview = 0.0;
        }
        let mut charts = BTreeMap::new();
        // Lower case, since Windows file names ignore case.
        let mut taken: HashSet<String> = [SONG, PROJECT, AUTOSAVE].map(String::from).into();
        let played: Vec<(&Difficulty, u8, Arc<Chart>)> = project
            .charts
            .iter()
            .map(|(d, s)| (d, s.level, project.played(&s.chart)))
            .filter(|p| !p.2.notes.is_empty())
            .collect();
        let old_name = |d: &Difficulty| old.and_then(|o| o.song.charts.get(d)).map(|r| r.file.clone());
        // Existing names first, so that a new chart never takes the file of an old one.
        for has_name in [true, false] {
            for (difficulty, level, chart) in played.iter().filter(|p| old_name(p.0).is_some() == has_name) {
                let stem = difficulty.file_stem();
                let names = old_name(difficulty)
                    .into_iter()
                    .chain([format!("{stem}.json")])
                    .chain((2..).map(|i| format!("{stem}-{i}.json")));
                let file = names.into_iter().find(|n| taken.insert(n.to_lowercase())).expect("there are endless names");
                song.charts.insert(**difficulty, ChartRef { file, level: *level });
                charts.insert(**difficulty, chart.clone());
            }
        }
        Self { song, charts }
    }

    /// `old` supplies the sources and the mix, which are not in the published files.
    pub fn into_project(mut self, old: Option<&Project>) -> Project {
        let refs = std::mem::take(&mut self.song.charts);
        let charts = refs
            .into_iter()
            .filter_map(|(d, r)| Some((d, Sheet { level: r.level, chart: self.charts.remove(&d)? })))
            .collect();
        let (sources, mix) = old.map(|p| (p.sources.clone(), p.mix.clone())).unwrap_or_default();
        Project { version: PROJECT_VERSION, sources, song: self.song, charts, mix }
    }

    pub fn fingerprint(&self) -> u64 {
        let charts: Vec<u64> = self.charts.values().map(|c| fingerprint(c)).collect();
        let bytes = serde_json::to_vec(&(&self.song, charts)).unwrap_or_default();
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
    }

    pub fn playable(&self) -> bool {
        self.charts.values().all(|c| c.validate().is_ok())
    }

    /// `song.json` is written last, so a crash never leaves it pointing at missing charts.
    pub fn write(&self, dir: &Path) -> Result<(), EditError> {
        for (difficulty, r) in &self.song.charts {
            replace(dir, &r.file, &*self.charts[difficulty])?;
        }
        replace(dir, SONG, &self.song)
    }
}

/// Writes a file unless the content is the same. A file that does not parse is copied to the backups first, since it
/// may be a hand edit with a typo.
fn replace<T: Serialize + DeserializeOwned + PartialEq>(dir: &Path, file: &str, value: &T) -> Result<(), EditError> {
    let path = dir.join(file);
    match read_json::<T>(&path) {
        Ok(old) if old == *value => return Ok(()),
        Err(e) if path.is_file() => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            log::warn!("{e}; keeping a copy in {BACKUPS}");
            copy_aside(dir, &path, &format!("unreadable-{name}"))?;
        }
        _ => {}
    }
    Ok(write_json(&path, value)?)
}

fn copy_aside(dir: &Path, path: &Path, name: &str) -> Result<(), EditError> {
    let backups = dir.join(BACKUPS);
    std::fs::create_dir_all(&backups).map_err(EditError::io(&backups))?;
    std::fs::copy(path, backups.join(name)).map_err(EditError::io(path))?;
    Ok(())
}

/// Copies `song.json` and all charts to the backups.
pub fn set_aside(dir: &Path) -> Result<(), EditError> {
    for file in std::fs::read_dir(dir).map_err(EditError::io(dir))?.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if file.path().is_file() && name.ends_with(".json") && ![PROJECT, AUTOSAVE].contains(&name.as_str()) {
            copy_aside(dir, &file.path(), &format!("unreadable-{name}"))?;
        }
    }
    Ok(())
}

/// A song folder as it was opened.
pub struct Loaded {
    pub project: Project,
    pub saves: u64,
    pub published: Option<u64>,
    /// `project.json` holds exactly this project.
    pub stored: bool,
    /// Saving was interrupted before the song was published.
    pub pending: bool,
}

/// Picks `project.json` or `published`, whichever changed last.
pub fn load(dir: &Path, published: Result<Option<Published>, SongError>) -> Result<Loaded, EditError> {
    let path = dir.join(PROJECT);
    if !path.exists() {
        let published = published?.ok_or_else(|| EditError::Nothing(dir.into()))?;
        return Ok(Loaded {
            project: published.into_project(None),
            saves: 0,
            published: None,
            stored: false,
            pending: false,
        });
    }
    let Stored { project, saves, published: known, pending } = Stored::read(&path)?;
    let mut loaded = Loaded { project, saves, published: known, stored: true, pending };
    match published {
        Ok(Some(p)) if !pending && known != Some(p.fingerprint()) => {
            log::info!("{}: the song was changed outside the editor; using that version", dir.display());
            loaded.project = p.into_project(Some(&loaded.project));
            loaded.stored = false;
        }
        Err(e) => log::warn!("{e}; using {PROJECT} instead"),
        _ => {}
    }
    Ok(loaded)
}

/// Saves a backup as `project-1.json` and shifts the older ones up.
pub fn back_up(dir: &Path, mut stored: Stored) -> Result<(), EditError> {
    // So that a backup copied over project.json wins over the published song.
    stored.pending = true;
    make_room(dir)?;
    Ok(write_json(&backup_path(dir, 1), &stored)?)
}

/// Backs up `project.json` unless it already holds `project`, as after a save that could not publish the song.
pub fn back_up_project_file(dir: &Path, project: &Project) -> Result<(), EditError> {
    let path = dir.join(PROJECT);
    match Stored::read(&path) {
        Ok(stored) if stored.project == *project => Ok(()),
        Ok(stored) => back_up(dir, stored),
        Err(_) if !path.exists() => Ok(()),
        Err(e) => {
            log::warn!("{e}; keeping it as it is");
            make_room(dir)?;
            copy_aside(dir, &path, "project-1.json")
        }
    }
}

fn backup_path(dir: &Path, number: usize) -> PathBuf {
    dir.join(BACKUPS).join(format!("project-{number}.json"))
}

fn make_room(dir: &Path) -> Result<(), EditError> {
    for i in (1..KEEP_BACKUPS).rev() {
        let from = backup_path(dir, i);
        if from.exists() {
            std::fs::rename(&from, backup_path(dir, i + 1)).map_err(EditError::io(from))?;
        }
    }
    Ok(())
}

/// Resolves a file name from a song package. `None` for anything outside the song folder, since songs come from
/// strangers.
pub fn inside(dir: &Path, file: &str) -> Option<PathBuf> {
    let ok = !file.is_empty() && Path::new(file).components().all(|c| matches!(c, Component::Normal(_)));
    ok.then(|| dir.join(file))
}
