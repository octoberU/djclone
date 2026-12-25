//! Beat tracking and stem separation of a song, run by external tools in the background, and finding its key.

use djc_analysis::{Timing, find_scale};
use djc_audio::Clip;
use djc_core::Scale;
use djc_jobs::{Job, Stems, Tools, known_stems, setup, stems, timing, timing_is_known};
use std::path::{Path, PathBuf};

pub enum Step<T> {
    Waiting,
    Running(Job<T>),
    /// Not needed: already known, set by hand, or the tool is not installed.
    Off,
    Failed(String),
    Done,
}

impl<T> Step<T> {
    pub fn running(&self) -> bool {
        matches!(self, Step::Running(_))
    }
    /// Returns the result once.
    fn poll(&mut self, block: bool) -> Option<T> {
        let Step::Running(job) = self else { return None };
        match if block { Some(job.wait()) } else { job.poll() }? {
            Ok(found) => {
                *self = Step::Done;
                Some(found)
            }
            Err(e) => {
                log::warn!("{e:#}");
                *self = Step::Failed(format!("{e:#}"));
                None
            }
        }
    }
}

pub struct SongWork {
    audio: PathBuf,
    pub timing: Step<Timing>,
    pub stems: Step<Stems>,
    /// Only started by [`Self::find_scale`].
    pub scale: Step<Scale>,
    /// Whether the tools are installed. Both are optional.
    pub finds_beats: bool,
    pub splits_songs: bool,
    /// `Setup::changes` when they were looked for.
    looked: Option<u32>,
}

/// Results since the last poll.
#[derive(Default)]
pub struct News {
    pub timing: Option<Timing>,
    pub stems: Option<Stems>,
    pub scale: Option<Scale>,
}

impl SongWork {
    pub fn new(audio: PathBuf) -> Self {
        Self {
            audio,
            timing: Step::Waiting,
            stems: Step::Waiting,
            scale: Step::Off,
            finds_beats: true,
            splits_songs: true,
            looked: None,
        }
    }

    /// The recording was copied somewhere else. A running job carries on with the old file, which is identical.
    pub fn moved(&mut self, audio: PathBuf) {
        self.audio = audio;
        // The previous owner did not keep the stems. They are cached on disk, so asking again is quick.
        if matches!(self.stems, Step::Done) {
            self.stems = Step::Waiting;
        }
    }

    /// `offline` waits for the result, so that captures do not depend on timing.
    pub fn poll(&mut self, offline: bool) -> News {
        News { timing: self.timing.poll(offline), stems: self.stems.poll(offline), scale: self.scale.poll(offline) }
    }

    /// Finds out which notes the song uses. Takes about a second and needs no tools.
    pub fn find_scale(&mut self) {
        let audio = self.audio.clone();
        self.scale = Step::Running(Job::start(move |_| {
            find_scale(&Clip::load(&audio)?).ok_or_else(|| anyhow::anyhow!("There is too little music in it"))
        }));
    }
}

/// Starts the next jobs. All beats go before any stems, because fitting the songs together needs them.
pub fn go_on(songs: &mut [&mut SongWork], root: &Path, offline: bool) {
    let now = Some(setup().changes());
    if !songs.iter().any(|s| matches!(s.timing, Step::Waiting) || matches!(s.stems, Step::Waiting) || s.looked != now) {
        return;
    }
    let tools = Tools::find(root);
    for s in songs.iter_mut() {
        (s.finds_beats, s.splits_songs, s.looked) = (tools.finds_beats(), tools.splits_songs(), now);
        if matches!(s.timing, Step::Waiting) {
            s.timing = if !offline && s.finds_beats || timing_is_known(&tools, &s.audio) {
                Step::Running(timing(&tools, &s.audio))
            } else {
                Step::Off
            };
        }
    }
    if songs.iter().any(|s| s.timing.running()) {
        return;
    }
    for s in songs {
        if matches!(s.stems, Step::Waiting) {
            s.stems = if !offline && s.splits_songs || known_stems(&tools, &s.audio).is_some() {
                Step::Running(stems(&tools, &s.audio))
            } else {
                Step::Off
            };
        }
    }
}
