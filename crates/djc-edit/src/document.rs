use crate::files::{self, AUTOSAVE, PROJECT, Published, Stored};
use crate::{EditError, NewSong, Project, create};
use djc_core::{Chart, Scale};
use djc_song::write_json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_UNDO: usize = 500;

/// Result of [`Document::save`]. The project itself is saved in both cases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Playable,
    /// With the reasons. The version published before, if any, stays in place.
    NotPlayable(Vec<String>),
}

/// A snapshot. States are compared by id instead of by content.
struct State {
    id: u64,
    project: Project,
}

struct Step {
    what: String,
    /// The project before the step (undo list) or after it (redo list).
    state: State,
}

/// An open project with its undo history.
pub struct Document {
    id: String,
    dir: PathBuf,
    now: State,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Key of the edits being merged into the newest undo step.
    merging: Option<String>,
    revision: u64,
    /// State id that is on disk, and published if it could be.
    saved: Option<u64>,
    /// State id in `autosave.json`.
    autosaved: Option<u64>,
    recovered: bool,
    /// Whether `project.json` holds the version this document came from.
    stored: bool,
    saves: u64,
    published: Option<u64>,
}

impl Document {
    pub fn create(songs: &Path, new: NewSong) -> Result<Self, EditError> {
        Self::open(&create::create(songs, new)?)
    }

    pub fn open(dir: &Path) -> Result<Self, EditError> {
        let loaded = files::load(dir, Published::read(dir))?;
        let mut doc = Self {
            id: dir.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            dir: dir.into(),
            now: State { id: 0, project: loaded.project },
            undo: vec![],
            redo: vec![],
            merging: None,
            revision: 0,
            // An interrupted save has to be finished, so it counts as unsaved.
            saved: (!loaded.pending).then_some(0),
            autosaved: None,
            recovered: false,
            stored: loaded.stored,
            saves: loaded.saves,
            published: loaded.published,
        };
        doc.recover();
        Ok(doc)
    }

    fn recover(&mut self) {
        let path = self.dir.join(AUTOSAVE);
        if !path.exists() {
            return;
        }
        match Stored::read(&path) {
            Err(e) => log::warn!("unsaved work could not be recovered: {e}"),
            // Left over from a save that was interrupted before removing it.
            Ok(auto) if auto.saves < self.saves => {}
            Ok(auto) => {
                if self.edit("Recover unsaved work", |p| *p = auto.project) {
                    self.recovered = true;
                    self.autosaved = Some(self.now.id);
                }
            }
        }
    }

    /// The folder's name.
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    pub fn project(&self) -> &Project {
        &self.now.project
    }

    /// Absolute paths of green, red, blue and backing. Paths outside the song folder are dropped.
    pub fn stem_paths(&self) -> [Option<PathBuf>; 4] {
        self.now.project.song.audio.list().map(|s| s.and_then(|f| files::inside(&self.dir, f)))
    }

    /// Absolute path of a file named in the project. `None` if it is outside the song folder.
    pub fn path(&self, file: &str) -> Option<PathBuf> {
        files::inside(&self.dir, file)
    }

    /// Returns whether anything changed. `what` is shown to the user, like "Change title".
    ///
    /// Invalid tempos and non-finite numbers are reverted, because the saved project could not be opened again.
    pub fn edit(&mut self, what: &str, f: impl FnOnce(&mut Project)) -> bool {
        self.change(what, None, f)
    }

    /// Consecutive edits with the same key become one undo step (typing in a field, dragging a note), until
    /// [`Self::settle`] or a different edit.
    pub fn edit_merged(&mut self, what: &str, key: &str, f: impl FnOnce(&mut Project)) -> bool {
        self.change(what, Some(key), f)
    }

    fn change(&mut self, what: &str, key: Option<&str>, f: impl FnOnce(&mut Project)) -> bool {
        let mut project = self.now.project.clone();
        f(&mut project);
        project.keep_loadable(&self.now.project);
        if project == self.now.project {
            return false;
        }
        self.revision += 1;
        let before = std::mem::replace(&mut self.now, State { id: self.revision, project });
        if key.is_none() || self.merging.as_deref() != key {
            if self.undo.len() == MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(Step { what: what.into(), state: before });
            self.merging = key.map(String::from);
        }
        self.redo.clear();
        true
    }

    /// Stores the notes of a recording. Not an undo step, because the user changed nothing.
    pub fn learn_scale(&mut self, song: usize, scale: Scale) {
        if let Some(source) = self.now.project.sources.get_mut(song) {
            source.scale = Some(scale);
            self.revision += 1;
        }
    }

    /// Ends merging: the next edit starts a new undo step.
    pub fn settle(&mut self) {
        self.merging = None;
    }

    /// Returns the name of the undone step.
    pub fn undo(&mut self) -> Option<String> {
        let step = self.undo.pop()?;
        let state = self.swap(step.state);
        self.redo.push(Step { what: step.what.clone(), state });
        Some(step.what)
    }

    /// Returns the name of the redone step.
    pub fn redo(&mut self) -> Option<String> {
        let step = self.redo.pop()?;
        let state = self.swap(step.state);
        self.undo.push(Step { what: step.what.clone(), state });
        Some(step.what)
    }

    fn swap(&mut self, state: State) -> State {
        self.settle();
        self.revision += 1;
        std::mem::replace(&mut self.now, state)
    }

    pub fn can_undo(&self) -> Option<&str> {
        self.undo.last().map(|s| s.what.as_str())
    }
    pub fn can_redo(&self) -> Option<&str> {
        self.redo.last().map(|s| s.what.as_str())
    }

    /// Changes with every edit, undo and redo. For caches.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// False again after undoing back to the saved state.
    pub fn dirty(&self) -> bool {
        self.saved != Some(self.now.id)
    }

    /// Whether [`Self::open`] restored an autosave.
    pub fn recovered(&self) -> bool {
        self.recovered
    }

    /// Saves the project, and publishes it to the game if there are no blocking problems.
    pub fn save(&mut self) -> Result<Saved, EditError> {
        self.save_unless(None)
    }

    /// Saves the project without publishing it. `why` is reported in the result.
    pub fn save_draft(&mut self, why: String) -> Result<Saved, EditError> {
        self.save_unless(Some(why))
    }

    fn save_unless(&mut self, why_not: Option<String>) -> Result<Saved, EditError> {
        self.settle();
        let (disk, unreadable) = match Published::read(&self.dir) {
            Ok(disk) => (disk, false),
            Err(e) => {
                log::warn!("{e}; it will be replaced when the song can be played");
                (None, true)
            }
        };
        self.normalize(disk.as_ref());
        let mut blockers = self.blockers();
        blockers.extend(why_not);

        // Back up what is replaced, but only if it changes: saving twice in a row must not push out older backups.
        if self.dirty() || !self.stored {
            files::back_up_project_file(&self.dir, &self.now.project)?;
        }
        let seen = disk.as_ref().map(Published::fingerprint);
        if let Some(disk) = disk.clone()
            && seen != self.published
        {
            // Changed outside the editor, so no project file has it.
            let project = disk.into_project(Some(&self.now.project));
            files::back_up(&self.dir, Stored { project, saves: self.saves, published: seen, pending: true })?;
        }

        let next = blockers
            .is_empty()
            .then(|| Published::of(&self.now.project, disk.as_ref()))
            .filter(|n| disk.as_ref() != Some(n));
        if unreadable && next.is_some() {
            files::set_aside(&self.dir)?;
        }
        self.write_project(seen, next.is_some())?;
        if let Some(next) = next {
            // Only counts as saved once it is published too.
            self.saved = None;
            next.write(&self.dir)?;
            // Read back, because floats can change in the last digit on the way through JSON.
            let written = Published::read(&self.dir)?.map(|p| p.fingerprint());
            self.write_project(written, false)?;
        }
        self.saved = Some(self.now.id);
        // Harmless if it stays: it is older than the project now.
        if let Err(e) = self.remove_autosave() {
            log::warn!("{e}");
        }
        Ok(if blockers.is_empty() { Saved::Playable } else { Saved::NotPlayable(blockers) })
    }

    /// Sorts the charts. Those that match the published ones are left as they are, to keep their scoreboards.
    fn normalize(&mut self, disk: Option<&Published>) {
        for (difficulty, sheet) in &mut self.now.project.charts {
            if disk.and_then(|d| d.charts.get(difficulty)).is_some_and(|c| *c == sheet.chart) {
                continue;
            }
            let mut chart = Chart::clone(&sheet.chart);
            chart.normalize();
            if chart != *sheet.chart {
                sheet.chart = Arc::new(chart);
                self.revision += 1;
            }
        }
    }

    fn blockers(&self) -> Vec<String> {
        let mut why: Vec<String> =
            self.now.project.problems().into_iter().filter(|p| p.blocks).map(|p| p.text).collect();
        if why.is_empty() {
            // Expected until the first playable save, which writes them.
            let missing = self.stem_paths().into_iter().flatten().filter(|p| !p.is_file());
            why.extend(missing.map(|p| format!("The audio file {} is missing", p.display())));
        }
        why
    }

    fn write_project(&mut self, published: Option<u64>, pending: bool) -> Result<(), EditError> {
        let stored = Stored { project: self.now.project.clone(), saves: self.saves + 1, published, pending };
        write_json(&self.dir.join(PROJECT), &stored)?;
        (self.saves, self.published, self.stored) = (stored.saves, published, true);
        Ok(())
    }

    /// Writes `autosave.json` if there are unsaved changes since the last call.
    pub fn autosave(&mut self) -> Result<(), EditError> {
        if self.autosaved == Some(self.now.id) {
            return Ok(());
        }
        if !self.dirty() {
            // Undone back to the saved state, so an old autosave is obsolete.
            return if self.autosaved.is_some() { self.remove_autosave() } else { Ok(()) };
        }
        let stored =
            Stored { project: self.now.project.clone(), saves: self.saves, published: self.published, pending: false };
        write_json(&self.dir.join(AUTOSAVE), &stored)?;
        self.autosaved = Some(self.now.id);
        Ok(())
    }

    /// Discards the autosave when the user chose not to save. This state is not autosaved again.
    pub fn abandon(&mut self) -> Result<(), EditError> {
        self.remove_autosave()?;
        self.autosaved = Some(self.now.id);
        Ok(())
    }

    fn remove_autosave(&mut self) -> Result<(), EditError> {
        let path = self.dir.join(AUTOSAVE);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(EditError::io(path)(e)),
            _ => {
                self.autosaved = None;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{BACKUPS, SONG};
    use crate::testing::{Temp, chart, new_song, song_file, tap, write_song};
    use djc_core::{Chart, Difficulty, FaderChange, FaderPos, Lane, TempoMap};
    use djc_song::{Song, fingerprint, read_json};

    fn existing(t: &Temp) -> PathBuf {
        let dir = t.songs().join("song");
        write_song(&dir);
        dir
    }
    fn set_title(doc: &mut Document, title: &str) -> bool {
        doc.edit("Change title", |p| p.song.title = title.into())
    }
    fn add_note(doc: &mut Document, d: Difficulty, tick: i32) {
        assert!(doc.edit("Add note", |p| {
            Arc::make_mut(&mut p.charts.get_mut(&d).unwrap().chart).notes.push(tap(tick, Lane::Blue))
        }));
    }
    fn title(doc: &Document) -> &str {
        &doc.project().song.title
    }
    fn backup(dir: &Path, n: usize) -> Project {
        Stored::read(&dir.join(BACKUPS).join(format!("project-{n}.json"))).unwrap().project
    }
    fn backups(dir: &Path) -> usize {
        std::fs::read_dir(dir.join(BACKUPS)).map_or(0, |d| d.count())
    }

    #[test]
    fn undo_and_redo() {
        let t = Temp::new("undo");
        let mut doc = Document::open(&existing(&t)).unwrap();
        assert!(!doc.dirty() && doc.can_undo().is_none() && doc.undo().is_none());
        let mut seen = vec![doc.revision()];
        assert!(set_title(&mut doc, "A"));
        seen.push(doc.revision());
        assert!(!set_title(&mut doc, "A"), "a no-op adds no step");
        assert_eq!(doc.revision(), seen[1]);
        add_note(&mut doc, Difficulty::Hard, 960);
        seen.push(doc.revision());
        assert_eq!(doc.undo().as_deref(), Some("Add note"));
        seen.push(doc.revision());
        assert_eq!((doc.can_undo(), doc.can_redo()), (Some("Change title"), Some("Add note")));
        assert_eq!(doc.undo().as_deref(), Some("Change title"));
        seen.push(doc.revision());
        assert!(!doc.dirty() && title(&doc).is_empty());
        assert_eq!(doc.redo().as_deref(), Some("Change title"));
        seen.push(doc.revision());
        assert!(doc.dirty());
        set_title(&mut doc, "B");
        assert!(doc.can_redo().is_none(), "a new edit drops what was undone");
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 6);
    }

    #[test]
    fn history_is_limited() {
        let t = Temp::new("limit");
        let mut doc = Document::open(&existing(&t)).unwrap();
        for i in 0..MAX_UNDO + 10 {
            set_title(&mut doc, &i.to_string());
        }
        assert_eq!(std::iter::from_fn(|| doc.undo()).count(), MAX_UNDO);
        assert_eq!(title(&doc), "9");
    }

    #[test]
    fn typing_is_one_step() {
        let t = Temp::new("merge");
        let mut doc = Document::open(&existing(&t)).unwrap();
        let typed =
            |doc: &mut Document, key: &str, text: &str| doc.edit_merged("Type", key, |p| p.song.title = text.into());
        for text in ["H", "He", "Hey"] {
            assert!(typed(&mut doc, "title", text));
        }
        assert!(!typed(&mut doc, "title", "Hey"));
        doc.undo();
        assert_eq!(title(&doc), "");
        assert!(!doc.dirty());
        doc.redo();
        assert_eq!(title(&doc), "Hey");

        typed(&mut doc, "title", "Hey!");
        doc.settle();
        typed(&mut doc, "title", "Hey!!");
        typed(&mut doc, "other", "Hey!!!");
        set_title(&mut doc, "x");
        typed(&mut doc, "other", "y");
        let mut steps = vec![];
        while doc.undo().is_some() {
            steps.push(title(&doc).to_string());
        }
        assert_eq!(steps, ["x", "Hey!!!", "Hey!!", "Hey!", "Hey", ""]);
    }

    #[test]
    fn saving_ends_a_merged_step() {
        let t = Temp::new("merge-save");
        let mut doc = Document::open(&existing(&t)).unwrap();
        doc.edit_merged("Type", "title", |p| p.song.title = "A".into());
        doc.save().unwrap();
        doc.edit_merged("Type", "title", |p| p.song.title = "AB".into());
        assert!(doc.dirty());
        doc.undo();
        assert_eq!(title(&doc), "A");
        assert!(!doc.dirty());
    }

    #[test]
    fn an_edit_cannot_make_the_project_unreadable() {
        let t = Temp::new("nan");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        assert!(!doc.edit("Tempo", |p| p.song.tempo = TempoMap::constant(0.0, 0.0)));
        assert!(!doc.edit("Preview", |p| p.song.preview = f64::NAN));
        assert!(!doc.edit("Volume", |p| p.song.gain = f32::INFINITY));
        assert!(doc.edit("Tempo", |p| p.song.tempo = TempoMap::constant(90.0, 0.1)));
        doc.save().unwrap();
        assert_eq!(Document::open(&dir).unwrap().project().song.tempo.changes[0].bpm, 90.0);
    }

    #[test]
    fn saving_an_untouched_song_keeps_everything() {
        let t = Temp::new("untouched");
        let dir = existing(&t);
        // normalize() would drop this redundant move, which changes the fingerprint and starts a new scoreboard.
        let odd = Chart { fader: vec![FaderChange { tick: 0, pos: FaderPos::Center }], ..chart() };
        write_json(&dir.join("hard.json"), &odd).unwrap();
        let read = |f: &str| std::fs::read(dir.join(f)).unwrap();
        let before = (read(SONG), read("hard.json"));
        let mut doc = Document::open(&dir).unwrap();
        assert_eq!(doc.save().unwrap(), Saved::Playable);
        assert!((read(SONG), read("hard.json")) == before);
        let song = Song::open(&dir).unwrap();
        assert_eq!(song.file, song_file());
        assert_eq!(song.compiled(Difficulty::Hard).unwrap().1, fingerprint(&odd));

        // Changing only metadata keeps the scoreboard too.
        set_title(&mut doc, "New name");
        doc.save().unwrap();
        let song = Song::open(&dir).unwrap();
        assert_eq!(song.file, djc_song::SongFile { title: "New name".into(), ..song_file() });
        assert_eq!(song.compiled(Difficulty::Hard).unwrap().1, fingerprint(&odd));
    }

    #[test]
    fn a_draft_becomes_playable() {
        let t = Temp::new("draft");
        let mut doc = Document::create(&t.songs(), new_song(&t, &["One", "Two"])).unwrap();
        let dir = doc.dir().to_path_buf();
        for file in ["green.wav", "blue.wav"] {
            std::fs::write(dir.join(file), "sound").unwrap();
        }
        assert_eq!(doc.save().unwrap(), Saved::NotPlayable(vec!["There are no notes yet".into()]));
        assert!(!dir.join(SONG).exists());
        doc.edit("Add chart", |p| {
            let sheet = p.charts[&Difficulty::Expert].clone();
            p.charts.insert(Difficulty::Easy, sheet);
        });
        // Out of order.
        add_note(&mut doc, Difficulty::Expert, 960);
        add_note(&mut doc, Difficulty::Expert, 480);
        assert_eq!(doc.save().unwrap(), Saved::Playable);
        assert!(!doc.dirty());
        let song = Song::open(&dir).unwrap();
        assert_eq!(song.file.charts.keys().collect::<Vec<_>>(), [&Difficulty::Expert], "the empty chart is left out");
        assert_eq!(song.compiled(Difficulty::Expert).unwrap().0.notes.len(), 2);
        let again = Document::open(&dir).unwrap();
        assert_eq!(again.project(), doc.project());
        assert_eq!(again.project().charts.len(), 2);
        assert!(!again.dirty());
    }

    #[test]
    fn a_project_from_before_the_mix_gets_one() {
        let t = Temp::new("version-1");
        let mut doc = Document::create(&t.songs(), new_song(&t, &["One", "Two"])).unwrap();
        add_note(&mut doc, Difficulty::Expert, 960);
        doc.save().unwrap();
        // As version 1 wrote it, with only song A audible.
        let path = doc.dir().join(PROJECT);
        let mut json: serde_json::Value = read_json(&path).unwrap();
        let project = json.as_object_mut().unwrap();
        project.remove("mix");
        project["version"] = 1.into();
        project["song"]["audio"] = serde_json::json!({ "backing": "sources/a.mp3" });
        project["song"]["gain"] = 0.6.into();
        for s in project["sources"].as_array_mut().unwrap() {
            *s = serde_json::json!({ "file": s["file"], "title": s["title"], "artist": s["artist"], "tempo": s["tempo"], "length": s["length"] });
        }
        project["sources"][1]["tempo"]["changes"][0]["bpm"] = 150.0.into();
        write_json(&path, &json).unwrap();

        let old = Document::open(doc.dir()).unwrap();
        let p = old.project();
        let mix = p.mix.as_ref().unwrap();
        assert_eq!((mix.rows.len(), mix.clips().count(), mix.bpm), (3, 2, 150.0));
        assert_eq!(
            (p.song.tempo.changes[0].bpm, p.song.audio.list()),
            (150.0, [Some("green.wav"), None, Some("blue.wav"), None])
        );
        assert_eq!(p.charts[&Difficulty::Expert].chart.notes.len(), 1);
        assert!(!old.dirty());
    }

    #[test]
    fn the_mix_decides_tempo_and_length() {
        let t = Temp::new("follow");
        let mut doc = Document::create(&t.songs(), new_song(&t, &["One", "Two"])).unwrap();
        doc.edit("Tempo", |p| p.set_mix_bpm(150.0));
        assert_eq!(doc.project().song.tempo.changes[0].bpm, 150.0);
        assert!(!doc.edit("Tempo", |p| p.song.tempo.offset = 9.0));
        let id = doc.project().mix.as_ref().unwrap().rows[0].clips[0].id;
        doc.edit("Remove song A", |p| p.mix.as_mut().unwrap().remove(&[id]));
        assert_eq!(doc.project().song.audio.list(), [None, None, Some("blue.wav"), None]);
        doc.undo();
        doc.undo();
        assert_eq!(doc.project().song.tempo.changes[0].bpm, 120.0);
    }

    #[test]
    fn what_blocks_leaves_the_published_song_alone() {
        let t = Temp::new("blocked");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        add_note(&mut doc, Difficulty::Hard, 960);
        add_note(&mut doc, Difficulty::Hard, 960);
        doc.edit("Clear title", |p| p.song.tracks[0].title.clear());
        let Saved::NotPlayable(why) = doc.save().unwrap() else { panic!() };
        assert_eq!(why, ["Song 1 has no title", "Hard: notes in one lane overlap at 0:01"]);
        assert!(!doc.dirty());
        assert_eq!(Song::open(&dir).unwrap().file, song_file());
        assert_eq!(Song::open(&dir).unwrap().chart(Difficulty::Hard).unwrap(), chart());
        // The invalid draft opens again, not the published version.
        let again = Document::open(&dir).unwrap();
        assert_eq!(again.project(), doc.project());

        std::fs::remove_file(dir.join("green.wav")).unwrap();
        doc.undo();
        doc.undo();
        let Saved::NotPlayable(why) = doc.save().unwrap() else { panic!() };
        assert!(why[0].contains("green.wav is missing"), "{why:?}");
    }

    #[test]
    fn charts_keep_their_file_names() {
        let t = Temp::new("names");
        let dir = existing(&t);
        let mut file = song_file();
        file.charts.get_mut(&Difficulty::Hard).unwrap().file = "Expert.json".into();
        write_json(&dir.join(SONG), &file).unwrap();
        write_json(&dir.join("Expert.json"), &chart()).unwrap();
        let mut doc = Document::open(&dir).unwrap();
        doc.edit("Copy chart", |p| {
            let sheet = p.charts[&Difficulty::Hard].clone();
            p.charts.insert(Difficulty::Expert, sheet);
        });
        add_note(&mut doc, Difficulty::Expert, 960);
        assert_eq!(doc.save().unwrap(), Saved::Playable);
        let song = Song::open(&dir).unwrap();
        assert_eq!(
            (song.file.charts[&Difficulty::Hard].file.as_str(), song.file.charts[&Difficulty::Expert].file.as_str()),
            ("Expert.json", "expert-2.json")
        );
        assert_eq!(song.chart(Difficulty::Hard).unwrap(), chart());

        // Removing a difficulty leaves its file.
        doc.edit("Remove chart", |p| _ = p.charts.remove(&Difficulty::Expert));
        doc.save().unwrap();
        assert_eq!(Song::open(&dir).unwrap().file.charts.len(), 1);
        assert!(dir.join("expert-2.json").exists());
    }

    #[test]
    fn backups_rotate() {
        let t = Temp::new("backups");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        let original = doc.project().clone();
        add_note(&mut doc, Difficulty::Hard, 960);
        set_title(&mut doc, "1");
        doc.save().unwrap();
        assert_eq!(backup(&dir, 1), original);
        for _ in 0..3 {
            doc.save().unwrap();
        }
        assert_eq!(backups(&dir), 1, "saving without changes keeps the older backups");
        for i in 2..=5 {
            set_title(&mut doc, &i.to_string());
            doc.save().unwrap();
        }
        assert_eq!((backup(&dir, 1).song.title.as_str(), backup(&dir, 5)), ("4", original));
        set_title(&mut doc, "6");
        doc.save().unwrap();
        assert_eq!((backups(&dir), backup(&dir, 5).song.title.as_str()), (5, "1"));

        // A backup copied over project.json wins over the published song.
        std::fs::copy(dir.join(BACKUPS).join("project-3.json"), dir.join(PROJECT)).unwrap();
        let mut doc = Document::open(&dir).unwrap();
        assert_eq!(title(&doc), "3");
        assert!(doc.dirty());
        doc.save().unwrap();
        assert_eq!(Song::open(&dir).unwrap().file.title, "3");
    }

    #[test]
    fn changes_from_outside_win() {
        let t = Temp::new("outside");
        let mut doc = Document::create(&t.songs(), new_song(&t, &["One"])).unwrap();
        let dir = doc.dir().to_path_buf();
        std::fs::write(dir.join("green.wav"), "sound").unwrap();
        add_note(&mut doc, Difficulty::Expert, 0);
        doc.save().unwrap();
        let (mine, sources) = (doc.project().clone(), doc.project().sources.clone());
        write_json(&dir.join("expert.json"), &chart()).unwrap();

        let mut doc = Document::open(&dir).unwrap();
        assert_eq!(*doc.project().charts[&Difficulty::Expert].chart, chart());
        assert_eq!(doc.project().sources, sources);
        assert!(!doc.dirty());
        let theirs = doc.project().clone();
        set_title(&mut doc, "Mine again");
        doc.save().unwrap();
        assert_eq!((backup(&dir, 1), backup(&dir, 2)), (theirs, mine));
        assert_eq!(title(&Document::open(&dir).unwrap()), "Mine again");
    }

    #[test]
    fn a_change_from_outside_while_open_is_backed_up() {
        let t = Temp::new("while-open");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        doc.save().unwrap();
        let theirs = Chart { notes: vec![tap(4800, Lane::Red)], ..Default::default() };
        write_json(&dir.join("hard.json"), &theirs).unwrap();
        doc.edit("Clear", |p| p.charts.clear());
        assert!(matches!(doc.save().unwrap(), Saved::NotPlayable(_)));
        assert_eq!(*backup(&dir, 1).charts[&Difficulty::Hard].chart, theirs);
        assert!(Document::open(&dir).unwrap().project().charts.is_empty(), "what was saved last wins");
    }

    #[test]
    fn unsaved_work_is_recovered() {
        let t = Temp::new("recover");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        doc.autosave().unwrap();
        assert!(!dir.join(AUTOSAVE).exists());
        set_title(&mut doc, "Unsaved");
        doc.autosave().unwrap();
        let written = || std::fs::metadata(dir.join(AUTOSAVE)).unwrap().modified().unwrap();
        let first = written();
        std::thread::sleep(std::time::Duration::from_millis(20));
        doc.autosave().unwrap();
        assert_eq!(written(), first, "nothing changed, nothing written");
        drop(doc);

        let mut doc = Document::open(&dir).unwrap();
        assert!(doc.recovered() && doc.dirty());
        assert_eq!((title(&doc), doc.can_undo()), ("Unsaved", Some("Recover unsaved work")));
        doc.undo();
        assert!(!doc.dirty() && title(&doc).is_empty());
        doc.redo();
        doc.save().unwrap();
        assert!(!dir.join(AUTOSAVE).exists());
        assert!(!Document::open(&dir).unwrap().recovered());

        set_title(&mut doc, "Never mind");
        doc.autosave().unwrap();
        doc.abandon().unwrap();
        doc.autosave().unwrap();
        assert!(!dir.join(AUTOSAVE).exists());

        set_title(&mut doc, "Undone");
        doc.autosave().unwrap();
        doc.undo();
        doc.undo();
        assert!(!doc.dirty());
        doc.autosave().unwrap();
        assert!(!dir.join(AUTOSAVE).exists());
    }

    #[test]
    fn useless_autosaves_are_ignored() {
        let t = Temp::new("useless");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        set_title(&mut doc, "Old");
        doc.autosave().unwrap();
        let old = std::fs::read(dir.join(AUTOSAVE)).unwrap();
        set_title(&mut doc, "Saved");
        doc.save().unwrap();
        let same = std::fs::read(dir.join(PROJECT)).unwrap();
        // Older than the save, identical to the project, and damaged.
        for text in [old, same, b"{ half".to_vec()] {
            std::fs::write(dir.join(AUTOSAVE), text).unwrap();
            let doc = Document::open(&dir).unwrap();
            assert!(!doc.recovered() && !doc.dirty() && doc.can_undo().is_none());
            assert_eq!(title(&doc), "Saved");
        }
    }

    #[test]
    fn an_interrupted_save_loses_nothing() {
        let t = Temp::new("interrupted");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        set_title(&mut doc, "New");
        add_note(&mut doc, Difficulty::Hard, 960);
        doc.edit("Add chart", |p| {
            let sheet = p.charts[&Difficulty::Hard].clone();
            p.charts.insert(Difficulty::Expert, sheet);
        });
        doc.autosave().unwrap();
        // A folder named expert.json makes the save fail after the first chart.
        std::fs::create_dir(dir.join("expert.json")).unwrap();
        assert!(doc.save().is_err());
        assert!(doc.dirty());
        assert!(dir.join(AUTOSAVE).exists());
        let song = Song::open(&dir).unwrap();
        assert_eq!(song.file, song_file(), "song.json is written last");
        assert_eq!(song.chart(Difficulty::Hard).unwrap().notes.len(), 3);

        let mut again = Document::open(&dir).unwrap();
        assert_eq!(again.project(), doc.project());
        assert!(again.dirty() && !again.recovered());
        std::fs::remove_dir(dir.join("expert.json")).unwrap();
        assert_eq!(again.save().unwrap(), Saved::Playable);
        assert_eq!(Song::open(&dir).unwrap().file.charts.len(), 2);
        assert!(!Document::open(&dir).unwrap().dirty());
    }

    #[test]
    fn a_damaged_song_file_is_kept_when_replaced() {
        let t = Temp::new("damaged");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        doc.save().unwrap();
        std::fs::write(dir.join(SONG), "{ typo").unwrap();
        let mut again = Document::open(&dir).unwrap();
        assert_eq!(again.project(), doc.project());
        assert_eq!(again.save().unwrap(), Saved::Playable);
        assert_eq!(Song::open(&dir).unwrap().file, song_file());
        assert_eq!(std::fs::read(dir.join(BACKUPS).join("unreadable-song.json")).unwrap(), b"{ typo");
    }

    #[test]
    fn what_cannot_be_opened_says_why() {
        let t = Temp::new("errors");
        let dir = existing(&t);
        let why = |dir: &Path| Document::open(dir).err().unwrap();
        assert!(matches!(why(&t.songs()), EditError::Nothing(_)));
        let mut doc = Document::open(&dir).unwrap();
        doc.save().unwrap();
        let mut json: serde_json::Value = read_json(&dir.join(PROJECT)).unwrap();
        json["song"]["tempo"]["changes"][0]["bpm"] = 0.into();
        write_json(&dir.join(PROJECT), &json).unwrap();
        assert!(why(&dir).to_string().contains("BPM"));
        json["version"] = 99.into();
        json["song"] = "something new".into();
        write_json(&dir.join(PROJECT), &json).unwrap();
        assert!(matches!(why(&dir), EditError::Newer { version: 99, .. }));
    }

    #[test]
    fn paths_stay_inside_the_folder() {
        let t = Temp::new("paths");
        let mut doc = Document::open(&existing(&t)).unwrap();
        doc.edit("Audio", |p| p.song.audio.red = Some("../../secret.wav".into()));
        assert_eq!(
            doc.stem_paths(),
            [Some(doc.dir().join("green.wav")), None, None, Some(doc.dir().join("backing.wav"))]
        );
        assert_eq!(doc.path("C:\\secret.wav"), None);
        assert!(matches!(doc.save().unwrap(), Saved::NotPlayable(_)));
    }

    #[test]
    fn hand_edits_that_break_the_rules_are_kept() {
        let t = Temp::new("rules");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        // Valid JSON, but both notes are in the same place.
        let mut broken = chart();
        broken.notes = vec![tap(0, Lane::Red), tap(0, Lane::Red)];
        djc_song::write_json(&dir.join("hard.json"), &broken).unwrap();
        add_note(&mut doc, Difficulty::Hard, 960);
        assert_eq!(doc.save().unwrap(), Saved::Playable);
        assert_eq!(read_json::<Chart>(&dir.join(BACKUPS).join("unreadable-hard.json")).unwrap(), broken);
    }

    #[test]
    fn a_save_that_keeps_failing_does_not_push_out_backups() {
        let t = Temp::new("failing");
        let dir = existing(&t);
        let mut doc = Document::open(&dir).unwrap();
        for name in ["1", "2"] {
            set_title(&mut doc, name);
            doc.save().unwrap();
        }
        let kept = backups(&dir);
        // A folder in place of the file cannot be replaced.
        std::fs::remove_file(dir.join(SONG)).unwrap();
        std::fs::create_dir(dir.join(SONG)).unwrap();
        set_title(&mut doc, "3");
        for _ in 0..5 {
            assert!(doc.save().is_err());
        }
        assert_eq!(backup(&dir, 1).song.title, "2");
        assert!(backups(&dir) <= kept + 2);
    }

    #[test]
    fn projects_with_impossible_tempos_are_refused() {
        let t = Temp::new("tempo");
        let mut doc = Document::create(&t.songs(), new_song(&t, &["a", "b"])).unwrap();
        doc.save().unwrap();
        let path = doc.dir().join(crate::files::PROJECT);
        let mut json: serde_json::Value = read_json(&path).unwrap();
        json["mix"]["bpm"] = 1e-6.into();
        djc_song::write_json(&path, &json).unwrap();
        assert!(Document::open(doc.dir()).is_err());
    }
}
