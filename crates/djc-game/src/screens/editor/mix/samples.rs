//! The user's own sounds for the samples row.

use crate::app::Cx;
use crate::screens::AUDIO;
use crate::screens::editor::Editor;
use crate::theme;
use anyhow::Context;
use djc_audio::Clip as Audio;
use djc_core::Tick;
use djc_edit::mix::{Clip, Sample, Sound};
use djc_platform::FilePicker;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

pub enum Adding {
    Picking(FilePicker),
    /// Copying and analysing. The tick is the playhead at the time.
    Reading(Receiver<anyhow::Result<Sample>>, Tick),
}

impl Editor {
    pub(super) fn pick_sample(&mut self, cx: &Cx) {
        if self.mix.adding.is_none() {
            self.mix.adding = Some(Adding::Picking(FilePicker::open(cx.window, "Add a sound", &AUDIO)));
        }
    }

    pub(super) fn take_samples(&mut self, cx: &mut Cx) {
        if self.writing() {
            return;
        }
        if let Some(path) = cx.desk.take_dropped().into_iter().next()
            && self.doc.project().mix.is_some()
        {
            self.read_sample(cx, path);
        }
        match self.mix.adding.take() {
            Some(Adding::Picking(mut picker)) => match picker.poll() {
                None => self.mix.adding = Some(Adding::Picking(picker)),
                Some(Some(path)) => self.read_sample(cx, path),
                Some(None) => {}
            },
            Some(Adding::Reading(rx, at)) => match rx.try_recv() {
                Ok(Ok(sample)) => self.add_sample(sample, at),
                Ok(Err(e)) => self.tell(format!("This sound could not be added: {e:#}"), theme::RED),
                Err(std::sync::mpsc::TryRecvError::Empty) => self.mix.adding = Some(Adding::Reading(rx, at)),
                Err(_) => {}
            },
            None => {}
        }
    }

    fn read_sample(&mut self, cx: &Cx, path: PathBuf) {
        let at = self.snap_mix(cx, self.tempo().ticks(self.transport.at()));
        let (tx, rx) = channel();
        let dir = self.doc.dir().to_path_buf();
        std::thread::spawn(move || _ = tx.send(copy(&dir, &path)));
        self.mix.adding = Some(Adding::Reading(rx, at));
    }

    fn add_sample(&mut self, sample: Sample, at: Tick) {
        let per_tick = self.mixture().seconds_per_tick();
        let mut added = None;
        self.edit_mix("Add a sound", None, |m| {
            let len = ((sample.length / per_tick).ceil() as Tick).max(1);
            m.samples.push(sample);
            let clip = Clip::new(Sound::Sample(m.samples.len() - 1), at, len, 0);
            if let Some(row) = m.rows.iter_mut().rev().find(|r| r.of.is_none()) {
                added = Some(row.id);
                row.clips.push(clip);
            }
        });
        let newest =
            added.and_then(|id| self.mixture().rows.iter().find(|r| r.id == id)?.clips.iter().map(|c| c.id).max());
        self.mix.selection = newest.into_iter().collect();
    }
}

/// Copies the file into the song folder, so the original can be moved or deleted.
fn copy(dir: &Path, path: &Path) -> anyhow::Result<Sample> {
    let length = Audio::load(path)?.seconds();
    let name = path.file_stem().context("no file name")?.to_string_lossy().into_owned();
    let plain: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).take(40).collect();
    let end = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let folder = dir.join("sources");
    std::fs::create_dir_all(&folder)?;
    let file = (1..)
        .map(|i| if i == 1 { format!("{plain}.{end}") } else { format!("{plain}-{i}.{end}") })
        .find(|f| !folder.join(f).exists())
        .context("no free name")?;
    std::fs::copy(path, folder.join(&file))?;
    Ok(Sample { file: format!("sources/{file}"), name, length })
}
