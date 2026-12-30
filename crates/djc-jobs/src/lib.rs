//! Runs the external tools that find beats and separate stems, in the background, and downloads them if they are
//! missing. Results are cached by a hash of the audio file. Nothing is sent anywhere. Also updates the game.

mod disc;
mod fetch;
mod job;
mod kit;
mod run;
mod setup;
mod stems;
/// What is different about the tools on this system.
#[cfg_attr(windows, path = "system/windows.rs")]
#[cfg_attr(target_os = "linux", path = "system/linux.rs")]
mod system;
mod timing;
pub mod update;

pub use disc::disc_music;
pub use job::{Job, Progress};
pub use kit::Kit;
pub use setup::{Need, Phase, Setup, Status, check_sources, need, setup};
pub use stems::{Stems, known as known_stems, stems};
pub use timing::{is_known as timing_is_known, timing};

use djc_audio::Clip;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Tools {
    external: PathBuf,
    cache: PathBuf,
}

impl Tools {
    /// Looks for the `external` folder in `root`, then in the folder of the game and its parents. Without one, the
    /// tools are in a folder of the user, so that they stay when the game is replaced by a newer version.
    pub fn find(root: &Path) -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let near =
            std::iter::once(root).chain(exe.ancestors().skip(1)).map(|p| p.join("external")).find(|p| p.is_dir());
        let shared = || Some(djc_platform::local_data()?.join("DJ Clone").join("tools"));
        let external = near.or_else(shared).unwrap_or_else(|| root.join("external"));
        Self::at(external, root.join("userdata/cache"))
    }

    fn at(external: PathBuf, cache: PathBuf) -> Self {
        // Absolute, because the programs run in other working directories.
        let full = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
        Self { external: full(external), cache: full(cache) }
    }

    /// Where the tools are, or will be.
    pub fn folder(&self) -> &Path {
        &self.external
    }

    pub fn finds_beats(&self) -> bool {
        timing::python(&self.external).is_some()
    }

    pub fn splits_songs(&self) -> bool {
        stems::program(&self.external).is_some() && stems::models(&self.external).is_some()
    }

    /// Cache folder of a recording. Creates it, and reads the whole file for the hash (FNV-1a).
    fn cached(&self, audio: &Path) -> anyhow::Result<PathBuf> {
        let bytes = std::fs::read(audio)?;
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        let dir = self.cache.join(format!("{hash:016x}"));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn needs(&self, file: &str) -> anyhow::Result<PathBuf> {
        let path = self.external.join(file);
        anyhow::ensure!(path.exists(), "{} is not installed", path.display());
        Ok(path)
    }
}

/// Temporary folder for a program's files, deleted when dropped.
struct Work(PathBuf);

impl Work {
    fn new(folder: &Path, name: &str) -> anyhow::Result<Self> {
        let dir = folder.join(name);
        // Left over if the game was closed in the middle.
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            log::warn!("{}: {e}", self.0.display());
        }
    }
}

/// The tools get our decoded samples, not the original file: MP3 decoders differ in where they start, and beats and
/// stems have to match to the sample.
fn write_wav(clip: &Clip, path: &Path, float: bool) -> anyhow::Result<()> {
    let format = if float { hound::SampleFormat::Float } else { hound::SampleFormat::Int };
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: clip.rate,
        bits_per_sample: if float { 32 } else { 16 },
        sample_format: format,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    let samples = clip.frames.iter().flatten();
    if float {
        samples.copied().try_for_each(|v| w.write_sample(v))?;
    } else {
        samples.map(|v| (v.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).try_for_each(|v| w.write_sample(v))?;
    }
    Ok(w.finalize()?)
}
