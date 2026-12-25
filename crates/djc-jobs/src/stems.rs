//! Stem separation with Ultimate Vocal Remover.

use crate::run::{guess, run, wait_for_turn};
use crate::{Job, Tools, Work, write_wav};
use anyhow::Context;
use djc_audio::Clip;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// In the order of the rows in the editor.
const NAMES: [&str; 4] = ["Drums", "Bass", "Vocals", "Other"];

/// Files for [`Clip::restore`]: drums, bass, vocals, other.
pub type Stems = [PathBuf; 4];

fn files(folder: &Path) -> Stems {
    NAMES.map(|n| folder.join(format!("{}.clip", n.to_lowercase())))
}

const PROGRAM: &str = "UVR_CLI.exe";
/// Exists while the installer runs, which starts with the program itself.
pub(crate) const UNFINISHED: &str = "uvr-unfinished";
/// Its entry in Windows' list of apps.
const APP: &str = "{744FA7A0-2DC3-4C20-96A6-211B09B8E5DC}_is1";

/// Ours, or the one that the player already had.
pub(crate) fn program(external: &Path) -> Option<PathBuf> {
    let ours = external.join("uvr").join(PROGRAM);
    if ours.is_file() && !external.join(UNFINISHED).exists() {
        return Some(ours);
    }
    // For tests of the download.
    if std::env::var_os("DJC_OWN_TOOLS").is_some() {
        return None;
    }
    let (folder, version) = djc_platform::installed(APP)?;
    // An unfinished one of ours is in that list too.
    let other = folder.join(PROGRAM);
    (version.starts_with("6.") && other != ours && other.is_file()).then_some(other)
}

/// The folder for `--models-dir`, if it has the model we use.
pub(crate) fn models(external: &Path) -> Option<PathBuf> {
    let has = |p: &PathBuf| p.join("Demucs_Models/v3_v4_repo/htdemucs.yaml").is_file();
    [external.join("models/uvr"), external.join("uvr/models")].into_iter().find(has)
}

/// The cached stems, if there are any. Hashes the file, so it is slow.
pub fn known(tools: &Tools, audio: &Path) -> Option<Stems> {
    let files = files(&tools.cached(audio).ok()?);
    files.iter().all(|f| f.is_file()).then_some(files)
}

pub fn stems(tools: &Tools, audio: &Path) -> Job<Stems> {
    let (tools, audio) = (tools.clone(), audio.to_path_buf());
    Job::start(move |progress| {
        progress.stage("Reading the song");
        let folder = tools.cached(&audio)?;
        let files = files(&folder);
        if files.iter().all(|f| f.is_file()) {
            return Ok(files);
        }
        let program = program(&tools.external).context("The stem tool is not installed")?;
        let models = models(&tools.external).context("The model of the stem tool is not installed")?;
        let home = program.parent().context("no folder")?;
        let clip = Clip::load(&audio)?;
        let _turn = wait_for_turn(progress)?;
        progress.stage("Starting the stem tool");
        let work = Work::new(&folder, "stems")?;
        let (song, out) = (work.0.join("song.wav"), work.0.join("out"));
        std::fs::create_dir(&out)?;
        // Float, because loud recordings and single stems can go above full scale.
        write_wav(&clip, &song, true)?;

        // It reports no progress, so estimate it. Seconds.
        let usual = 25.0 + clip.seconds() as f32 * 0.35;
        let start = Instant::now();
        let mut command = Command::new(&program);
        command.current_dir(home).arg("--models-dir").arg(models).arg("--user-data-dir").arg(work.0.join("settings"));
        command
            .args([
                "separate",
                "--method",
                "demucs",
                "--model",
                "v4 | htdemucs",
                "--format",
                "WAV",
                "--defaults",
                "--set",
                "wav_type_set=32-bit Float",
                "--output",
            ])
            .arg(&out)
            .arg(&song);
        run(&mut command, progress, |line| {
            if line.is_some_and(|l| l.contains("inference")) {
                progress.stage("Separating the stems");
            }
            progress.part(0.95 * guess(start.elapsed().as_secs_f32(), usual));
        })?;

        progress.stage("Keeping the stems");
        let made: Vec<PathBuf> = std::fs::read_dir(&out)?.flatten().map(|e| e.path()).collect();
        for (name, file) in NAMES.iter().zip(&files) {
            progress.check()?;
            let end = format!("({name}).wav");
            let path = made
                .iter()
                .find(|p| p.to_string_lossy().ends_with(&end))
                .with_context(|| format!("The {} are missing", name.to_lowercase()))?;
            let stem = Clip::load(path)?;
            let (is, want) = (stem.seconds(), clip.seconds());
            anyhow::ensure!(
                (is - want).abs() < 0.01,
                "The {} are {is:.2} s long, but the song is {want:.2} s",
                name.to_lowercase()
            );
            stem.store(file)?;
        }
        Ok(files)
    })
}
