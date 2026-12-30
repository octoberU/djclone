//! Keeps the sound of the mix up to date with the project: playback, overview waveform and saved audio.

use super::{Editor, Exporting, Leave, Waves};
use crate::app::Cx;
use crate::screens::work::{SongWork, Step, go_on};
use crate::widgets::card;
use crate::{look, theme};
use djc_analysis::{Timing, Waveform};
use djc_audio::{Clip, Music};
use djc_edit::mix::{Mix, Sound as Part};
use djc_edit::moves::stems;
use djc_edit::{Document, Project, Saved, Source, Timed, Vocals};
use djc_mix::{Bake, Ears, Export, Materials, State, StemFiles, Want, bake, is_baked, plan, wanted, wanted_with};
use djc_ui::{Canvas, Rect, rgba};
use std::path::MAIN_SEPARATOR;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// Seconds without a change before the overview is redrawn.
const SETTLED: f32 = 0.35;
pub(super) const SONGS: [&str; 2] = ["song A", "song B"];

/// What the current sound was made from.
#[derive(PartialEq)]
struct Made {
    mix: Mix,
    sources: Vec<Source>,
    gain: f32,
}

enum Saving {
    /// Until every clip is stretched to its tempo.
    Waiting,
    Writing(Bake),
}

pub struct Sound {
    pub materials: Materials,
    /// One per song.
    pub work: Vec<SongWork>,
    stems: StemFiles,
    pub wants: Vec<Want>,
    made: Option<Made>,
    /// Seconds until the overview is drawn.
    overview: Option<f32>,
    /// Revision of the project that it shows.
    drawn: Option<u64>,
    drawing: Option<Receiver<Waves>>,
    saving: Option<(Saving, Option<Leave>)>,
}

impl Sound {
    /// `None` for songs without a mix. `work` has jobs started before the editor opened.
    pub fn new(doc: &Document, work: Vec<SongWork>) -> Option<Self> {
        let project = doc.project();
        project.mix.as_ref()?;
        let mut begun = work.into_iter();
        let work = project
            .sources
            .iter()
            .map(|s| {
                let audio = doc.path(&s.file).unwrap_or_default();
                let mut w = begun.next().unwrap_or_else(|| SongWork::new(audio.clone()));
                w.moved(audio);
                if s.timed != Timed::Guess {
                    w.timing = Step::Off;
                }
                w
            })
            .collect();
        Some(Self {
            materials: Materials::new(doc.dir().join("cache")),
            work,
            stems: vec![None; project.sources.len()],
            wants: vec![],
            made: None,
            overview: None,
            drawn: None,
            drawing: None,
            saving: None,
        })
    }

    /// All clips are rendered in final quality.
    fn ready(&self, project: &Project) -> bool {
        self.missing(project).is_none() && !self.finding_key(project) && self.materials.ready()
    }
    /// Some vocals are not in their final key yet. False if it cannot be found, then they stay as they are.
    fn finding_key(&self, project: &Project) -> bool {
        (0..project.sources.len()).any(|s| project.vocal_shift(s).is_none())
            && !self.work.iter().any(|w| matches!(w.scale, Step::Failed(_)))
    }
    /// A song whose stems are used but missing.
    fn missing(&self, project: &Project) -> Option<usize> {
        let mix = project.mix.as_ref()?;
        mix.clips().find_map(|c| match c.sound {
            djc_edit::mix::Sound::Song(v) if !self.wants.iter().any(|w| w.sound == c.sound) => Some(v.song),
            _ => None,
        })
    }
    /// Why the mix cannot be written, if waiting does not help.
    fn hopeless(&self, project: &Project) -> Option<String> {
        if let Some(why) = self.materials.failure() {
            return Some(why.into());
        }
        let song = self.missing(project)?;
        match &self.work.get(song)?.stems {
            Step::Waiting | Step::Running(_) => None,
            Step::Failed(why) => Some(format!("the stems of {} are missing: {why}", SONGS[song.min(1)])),
            _ => Some(format!("the stems of {} are missing", SONGS[song.min(1)])),
        }
    }
    pub fn has_stems(&self, song: usize) -> bool {
        self.stems.get(song).is_some_and(Option::is_some)
    }
    #[cfg(test)]
    pub fn forget_stems(&mut self) {
        self.stems.iter_mut().for_each(|s| *s = None);
        self.work.iter_mut().for_each(|w| w.stems = Step::Off);
    }
    pub fn writing(&self) -> bool {
        matches!(self.saving, Some((Saving::Writing(_), _)))
    }
}

impl Editor {
    pub(super) fn update_sound(&mut self, cx: &mut Cx, dt: f32) {
        self.hear_news(cx);
        let Some(sound) = &mut self.sound else { return };
        let project = self.doc.project();
        let Some(own) = &project.mix else { return };
        // While mapping with help, what is tried out.
        let mix = self.assist.as_ref().and_then(|a| a.mix()).unwrap_or(own);
        // Most edits are notes, which do not affect the sound.
        let same = sound
            .made
            .as_ref()
            .is_some_and(|m| m.gain == project.song.gain && m.sources == project.sources && m.mix == *mix);
        // Its moves are made from every stem, so all of them have to be there.
        let more = self.assist.is_some().then(|| stems().map(Part::Song));
        sound.wants = wanted_with(project, self.doc.dir(), &sound.stems, more.into_iter().flatten());
        let fresh = if cx.offline {
            sound.materials.finish(&sound.wants);
            false
        } else {
            sound.materials.update(&sound.wants)
        };
        if fresh || !same {
            let heard = plan(mix, &sound.wants, &sound.materials, Ears::Editor);
            let audible = sound.wants.iter().any(|w| sound.materials.get(w.sound).is_some());
            if audible || self.transport.music.is_some() {
                let music = Music {
                    stems: Default::default(),
                    gain: project.song.gain,
                    live: Some(Arc::new(heard)),
                    around: self.transport.around(),
                };
                self.transport.replace(cx, Arc::new(music), &project.song.tempo, project.song.length);
            } else {
                self.transport.reshape(cx, &project.song.tempo, project.song.length);
            }
            sound.made = Some(Made { mix: mix.clone(), sources: project.sources.clone(), gain: project.song.gain });
            // What is only tried out is not in the picture of the song.
            let now = Some(self.doc.revision());
            if fresh || sound.drawn != now {
                sound.overview = Some(if cx.offline { 0.0 } else { SETTLED });
                sound.drawn = now;
            }
        }
        self.draw_overview(cx, dt);
        self.go_on_saving(cx);
    }

    fn hear_news(&mut self, cx: &mut Cx) {
        if self.writing() {
            return;
        }
        // Do not change rows during a drag.
        if self.mix.dragging() || self.compose.dragging() {
            return;
        }
        let Some(sound) = &mut self.sound else { return };
        go_on(&mut sound.work.iter_mut().collect::<Vec<_>>(), &cx.root, cx.offline);
        let matching = self.doc.project().sources.iter().any(|s| s.vocals == Vocals::Match);
        for (source, work) in self.doc.project().sources.iter().zip(&mut sound.work) {
            // Also starts again after an undo to before it was known.
            if matching && source.scale.is_none() && matches!(work.scale, Step::Off | Step::Done) {
                work.find_scale();
            }
        }
        let mut news = vec![];
        for (song, work) in sound.work.iter_mut().enumerate() {
            let n = work.poll(cx.offline);
            if let Some(files) = &n.stems {
                sound.stems[song] = Some(files.clone());
            }
            news.push(n);
        }
        for (song, n) in news.into_iter().enumerate() {
            if let Some(t) = n.timing {
                self.use_timing(song, t);
            }
            if let Some(scale) = n.scale {
                self.doc.learn_scale(song, scale);
            }
            if n.stems.is_some() && self.doc.project().sources.get(song).is_some_and(|s| !s.stems) {
                self.doc.edit(&format!("Split {} into stems", SONGS[song.min(1)]), |p| p.split(song));
                self.doc.settle();
            }
        }
    }

    /// Ignored if the beat was corrected by hand.
    fn use_timing(&mut self, song: usize, t: Timing) {
        if self.doc.project().sources.get(song).is_none_or(|s| s.timed != Timed::Guess) {
            return;
        }
        self.doc.edit(&format!("Find the beat of {}", SONGS[song.min(1)]), |p| {
            p.set_timing(song, t.tempo, Timed::Tool);
            p.sources[song].unsure = t.unsure;
        });
        self.doc.settle();
    }

    /// Waveform of the whole mix for the other tabs.
    fn draw_overview(&mut self, cx: &Cx, dt: f32) {
        let (Some(sound), Some(mix)) = (&mut self.sound, &self.doc.project().mix) else { return };
        if let Some(waves) =
            sound.drawing.as_ref().and_then(|rx| if cx.offline { rx.recv().ok() } else { rx.try_recv().ok() })
        {
            self.waves = Some(waves);
            sound.drawing = None;
        }
        let Some(left) = &mut sound.overview else { return };
        *left -= dt;
        if *left > 0.0 || sound.drawing.is_some() {
            return;
        }
        sound.overview = None;
        let plan = plan(mix, &sound.wants, &sound.materials, Ears::Game);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let lanes = plan.bake().map(|frames| Clip { rate: plan.rate, frames });
            _ = tx.send(Waves { all: Waveform::mix(&lanes.each_ref()), stems: Default::default() });
        });
        sound.drawing = Some(rx);
    }

    /// Saves, then leaves if asked to. Waits for the sound in the background if needed.
    pub(super) fn save(&mut self, cx: &mut Cx, then: Option<Leave>) {
        if matches!(self.export, Exporting::Packing(..)) {
            return self.tell("Still exporting. Save again in a moment.", look::ACID);
        }
        let project = self.doc.project();
        if project.problems().iter().any(|p| p.blocks) {
            // Only the project is saved. The game keeps the last playable version, so its sound has to stay as well.
            return self.finish_save(cx, None, then);
        }
        let (Some(sound), Some(mix)) = (&mut self.sound, &project.mix) else { return self.finish_save(cx, None, then) };
        sound.wants = wanted(project, self.doc.dir(), &sound.stems);
        if sound.missing(project).is_none()
            && !sound.finding_key(project)
            && is_baked(self.doc.dir(), mix, &sound.wants)
        {
            return self.finish_save(cx, None, then);
        }
        sound.saving = Some((Saving::Waiting, then));
        // In case the game closes before the sound is ready.
        if let Err(e) = self.doc.autosave() {
            log::warn!("automatic save failed: {e}");
        }
        self.tell("Saving as soon as the sound is ready…", look::ACID);
    }

    fn go_on_saving(&mut self, cx: &mut Cx) {
        let Some(sound) = &mut self.sound else { return };
        let project = self.doc.project();
        let then = match &sound.saving {
            Some((_, then)) => *then,
            None => return,
        };
        if matches!(sound.saving, Some((Saving::Waiting, _))) {
            if let Some(why) = sound.hopeless(project) {
                sound.saving = None;
                return self.finish_save(cx, Some(why), then);
            }
            if !sound.ready(project) {
                return;
            }
            let Some(mix) = &project.mix else { return };
            // Without the sounds that are only loaded to try something out.
            let wants = wanted(project, self.doc.dir(), &sound.stems);
            let plan = plan(mix, &wants, &sound.materials, Ears::Game);
            sound.saving = Some((Saving::Writing(bake(self.doc.dir(), mix, &wants, plan)), then));
        }
        let Some((Saving::Writing(bake), _)) = &sound.saving else { return };
        let Some(result) = (if cx.offline { Some(bake.wait()) } else { bake.poll() }) else { return };
        sound.saving = None;
        self.finish_save(cx, result.err().map(|e| format!("{e:#}")), then);
    }

    /// Saves the project, and the playable song unless `why_not` is set.
    fn finish_save(&mut self, cx: &mut Cx, why_not: Option<String>, then: Option<Leave>) {
        let saved = match why_not {
            None => self.doc.save(),
            Some(why) => self.doc.save_draft(why),
        };
        match saved {
            Ok(saved) => {
                let wanted = matches!(self.export, Exporting::Saving);
                match saved {
                    Saved::Playable if wanted => self.start_export(cx),
                    Saved::NotPlayable(why) if wanted => {
                        self.export = Exporting::No;
                        self.tell(format!("Saved, but it cannot be exported yet: {}", why.join(", ")), look::ACID);
                    }
                    Saved::Playable if self.solo() => self.tell(
                        "Saved. Ready to play. The game plays every track, not only the ones on solo.",
                        theme::GREEN,
                    ),
                    Saved::Playable => self.tell("Saved. Ready to play.", theme::GREEN),
                    Saved::NotPlayable(why) => {
                        self.tell(format!("Saved. Not playable yet: {}", why.join(", ")), look::ACID)
                    }
                }
                cx.library = djc_song::Library::for_game(&cx.root.join("songs"));
                self.autosaved = 0.0;
                if let Some(how) = then {
                    self.leave(cx, how);
                }
            }
            Err(e) => {
                self.export = Exporting::No;
                self.tell(format!("Could not save: {e}"), theme::RED);
            }
        }
    }

    fn start_export(&mut self, cx: &Cx) {
        self.export = Exporting::Packing(Export::start(self.doc.dir().to_path_buf(), cx.root.join("exports")), None);
        self.tell("Exporting…", look::ACID);
    }

    pub(super) fn update_export(&mut self, cx: &mut Cx) {
        let Exporting::Packing(export, then) = &self.export else { return };
        let Some(done) = (if cx.offline { Some(export.wait()) } else { export.poll() }) else { return };
        let then = *then;
        self.export = Exporting::No;
        match done {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.tell(format!("Exported to exports{MAIN_SEPARATOR}{name}"), theme::GREEN);
                if let Some(t) = &mut self.toast {
                    t.left = 8.0;
                }
                if let Some(how) = then {
                    self.leave(cx, how);
                }
            }
            Err(e) => self.tell(format!("Could not export: {e:#}"), theme::RED),
        }
    }

    fn solo(&self) -> bool {
        self.doc.project().mix.as_ref().is_some_and(|m| m.rows.iter().any(|r| r.solo))
    }

    /// Nothing may be edited while this is true.
    pub(super) fn writing(&self) -> bool {
        self.sound.as_ref().is_some_and(Sound::writing)
    }

    /// Dialog over everything.
    pub(super) fn draw_writing(&self, cx: &mut Cx, c: &mut Canvas) {
        if !self.writing() {
            return;
        }
        let area = c.bounds();
        c.rect(area.shift(-area.w / 2.0, -area.h / 2.0).grow(area.w), 0.0, rgba(0, 0.6));
        let r = Rect::new(660.0, 500.0, 600.0, 150.0);
        card(c, cx, r, 30.0, "Saving", look::CREAM);
        crate::widgets::text(c, cx, r.x + 30.0, r.y + 108.0, 26.0, look::CREAM, "Writing the sound of your mix…");
    }

    /// If the window is closed during writing, finish and then quit. Returns whether that is so.
    pub(super) fn quit_after_writing(&mut self) -> bool {
        match self.sound.as_mut().and_then(|s| s.saving.as_mut()) {
            Some((Saving::Writing(_), then)) => {
                *then = Some(Leave::Quit);
                true
            }
            _ => false,
        }
    }

    /// Progress of a sound, for its clips.
    pub(super) fn state_of(&self, sound: djc_edit::mix::Sound) -> State<'_> {
        self.sound.as_ref().map_or(State::Ready, |s| s.materials.state(sound))
    }
}
