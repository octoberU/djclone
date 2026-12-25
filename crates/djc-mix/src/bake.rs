//! Renders a mix to the WAV files the game plays, one per lane in use.

use crate::limiter::limit;
use crate::want::Fnv;
use crate::{RATE, Want};
use anyhow::Context;
use djc_audio::Plan;
use djc_edit::mix::{Mix, Route};
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Fingerprint of the mix that the files on disk were rendered from.
const NOTE: &str = "cache/rendered.txt";

/// Hash of everything that affects the rendered sound.
pub fn fingerprint(mix: &Mix, wants: &[Want]) -> String {
    let mut mix = mix.clone();
    // Solo only affects the editor.
    mix.rows.iter_mut().for_each(|r| r.solo = false);
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    h.write(&serde_json::to_vec(&mix).unwrap_or_default());
    for w in wants {
        h.write(w.key().as_bytes());
        h.write(&w.fit.first_bar.to_bits().to_le_bytes());
    }
    format!("{:016x}", h.finish())
}

/// Whether the files in the song folder are up to date.
pub fn is_baked(dir: &Path, mix: &Mix, wants: &[Want]) -> bool {
    lanes(mix).all(|l| dir.join(l.file()).is_file())
        && std::fs::read_to_string(dir.join(NOTE)).is_ok_and(|n| n == fingerprint(mix, wants))
}

fn lanes(mix: &Mix) -> impl Iterator<Item = Route> {
    Route::ALL.into_iter().filter(|&l| mix.uses(l))
}

/// A render in the background.
pub struct Bake(Receiver<anyhow::Result<()>>);

impl Bake {
    pub fn poll(&self) -> Option<anyhow::Result<()>> {
        match self.0.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("Writing the sound stopped unexpectedly"))),
        }
    }
    pub fn wait(&self) -> anyhow::Result<()> {
        self.0.recv().context("Writing the sound stopped unexpectedly")?
    }
}

/// `plan` has to be made for [`crate::Ears::Game`], with all sounds ready.
pub fn bake(dir: &Path, mix: &Mix, wants: &[Want], plan: Plan) -> Bake {
    let (tx, rx) = channel();
    let (dir, lanes, print) = (dir.to_path_buf(), lanes(mix).collect::<Vec<_>>(), fingerprint(mix, wants));
    std::thread::spawn(move || _ = tx.send(write(&dir, &lanes, &print, &plan)));
    Bake(rx)
}

fn write(dir: &Path, lanes: &[Route], print: &str, plan: &Plan) -> anyhow::Result<()> {
    let mut sound = plan.bake();
    let parts: Vec<(PathBuf, PathBuf)> = std::thread::scope(|s| {
        let jobs: Vec<_> = lanes
            .iter()
            .zip(sound.iter_mut().enumerate().filter(|(i, _)| lanes.iter().any(|l| *l as usize == *i)))
            .map(|(lane, (_, frames))| {
                s.spawn(move || {
                    limit(frames);
                    let part = dir.join(format!("{}.part", lane.file()));
                    write_wav(&part, frames).with_context(|| format!("{} could not be written", part.display()))?;
                    anyhow::Ok((part, dir.join(lane.file())))
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().expect("writing a file does not panic")).collect::<anyhow::Result<_>>()
    })?;
    // Replace the files only after all were written. The note stays empty meanwhile, so an interrupted run is not taken
    // for finished.
    let note = dir.join(NOTE);
    std::fs::create_dir_all(dir.join("cache"))?;
    std::fs::write(&note, "")?;
    for (part, file) in parts {
        std::fs::rename(&part, &file).with_context(|| format!("{} could not be replaced", file.display()))?;
    }
    Ok(std::fs::write(&note, print)?)
}

fn write_wav(path: &Path, frames: &[[f32; 2]]) -> anyhow::Result<()> {
    let spec =
        hound::WavSpec { channels: 2, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec)?;
    let mut fast = w.get_i16_writer(frames.len() as u32 * 2);
    frames.iter().flatten().for_each(|v| fast.write_sample((v * i16::MAX as f32).round() as i16));
    fast.flush()?;
    Ok(w.finalize()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Temp, mixed};
    use crate::{Ears, Materials, plan, wanted};
    use djc_audio::Clip;

    #[test]
    fn the_files_are_the_mix() {
        let t = Temp::new("bake");
        let (mut p, dir) = mixed(&t, 100.0, 120.0);
        // Loud enough to need the limiter.
        p.mix.as_mut().unwrap().rows[0].gain = 3.0;
        let wants = wanted(&p, &dir, &vec![]);
        let mix = p.mix.as_ref().unwrap();
        let mut m = Materials::new(dir.join("cache"));
        m.finish(&wants);
        let made = plan(mix, &wants, &m, Ears::Game);
        assert!(!is_baked(&dir, mix, &wants));
        bake(&dir, mix, &wants, made.clone()).wait().unwrap();
        assert!(is_baked(&dir, mix, &wants));
        let green = Clip::load(&dir.join("green.wav")).unwrap();
        assert!((green.seconds() - mix.length()).abs() < 1e-4);
        let peak = green.frames.iter().flatten().fold(0f32, |a, b| a.max(b.abs()));
        assert!((0.9..0.99).contains(&peak), "{peak}");
        let blue = Clip::load(&dir.join("blue.wav")).unwrap();
        assert!(blue.frames.iter().zip(&made.bake()[2]).all(|(a, b)| (a[0] - b[0]).abs() < 0.02));
        assert!(!dir.join("red.wav").exists() && !dir.join("green.wav.part").exists());

        let mut other = mix.clone();
        other.rows[0].solo = true;
        assert!(is_baked(&dir, &other, &wants), "solo is not part of the song");
        other.rows[0].gain = 1.0;
        assert!(!is_baked(&dir, &other, &wants));

        // Only the song that needs fitting is cached (100 to 120 BPM).
        assert_eq!(
            std::fs::read_dir(dir.join("cache"))
                .unwrap()
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|e| e == "clip"))
                .count(),
            1
        );
    }
}
