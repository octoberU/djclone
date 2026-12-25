//! Finds beats, bars and tempo changes with Mapperatorinator, a model trained on osu! maps.

use crate::run::{guess, percent, run, wait_for_turn};
use crate::{Job, Tools, Work, write_wav};
use anyhow::Context;
use djc_analysis::{Timing, read_points, tidy};
use djc_audio::Clip;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const FOUND: &str = "timing.osu";
/// Seconds until its first progress bar, mostly for loading the model.
const LOADING: f32 = 70.0;

/// The downloaded Python is complete in its folder. One that was set up by hand is a virtual environment.
pub(crate) fn python(external: &Path) -> Option<PathBuf> {
    ["mapper-env/python.exe", "mapper-env/Scripts/python.exe"]
        .map(|p| external.join(p))
        .into_iter()
        .find(|p| p.is_file())
}

/// Whether the result is cached. Hashes the file, so it is slow.
pub fn is_known(tools: &Tools, audio: &Path) -> bool {
    tools.cached(audio).is_ok_and(|f| f.join(FOUND).is_file())
}

pub fn timing(tools: &Tools, audio: &Path) -> Job<Timing> {
    let (tools, audio) = (tools.clone(), audio.to_path_buf());
    Job::start(move |progress| {
        progress.stage("Reading the song");
        let folder = tools.cached(&audio)?;
        let clip = Clip::load(&audio)?;
        // Cache the raw output, so that changes to `tidy` also apply to songs that were timed before.
        let found = folder.join(FOUND);
        if !found.is_file() {
            let python = python(&tools.external).context("The timing tool is not installed")?;
            let home = tools.needs("mapperatorinator")?;
            let model = tools.needs("models/mapperatorinator-v32")?;
            let _turn = wait_for_turn(progress)?;
            progress.stage("Starting the timing tool");
            let work = Work::new(&folder, "timing")?;
            let (song, out) = (work.0.join("song.wav"), work.0.join("out"));
            write_wav(&clip, &song, false)?;

            let start = Instant::now();
            run(&mut command(&python, &home, &model, &tools.external, &song, &out), progress, |line| {
                match line.and_then(percent) {
                    Some(p) => {
                        progress.stage("Finding the beat");
                        progress.part(0.6 + 0.4 * p / 100.0);
                    }
                    None => progress.part(0.6 * guess(start.elapsed().as_secs_f32(), LOADING)),
                }
            })?;
            let map = std::fs::read_dir(&out)?
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "osu"))
                .context("The timing tool found nothing")?;
            std::fs::rename(map, &found)?;
        }
        progress.stage("Fitting the beat");
        let points = read_points(&std::fs::read_to_string(&found)?);
        tidy(&points, &clip).context("No beat was found")
    })
}

fn command(python: &Path, home: &Path, model: &Path, external: &Path, song: &Path, out: &Path) -> Command {
    // Hydra overrides: backslashes and quotes are special.
    let quoted =
        |key: &str, path: &Path| format!("{key}='{}'", path.to_string_lossy().replace('\\', "/").replace('\'', "\\'"));
    let mut c = Command::new(python);
    c.current_dir(home).args([
        "inference.py",
        "-cn",
        "v32",
        "output_type=[TIMING]",
        "super_timing=false",
        "seed=1",
        "gamemode=0",
        "auto_select_gamemode_model=false",
        "attn_implementation=sdpa",
        "hydra.output_subdir=null",
    ]);
    c.args([
        quoted("model_path", model),
        quoted("audio_path", song),
        quoted("output_path", out),
        quoted("hydra.run.dir", &out.with_file_name("log")),
    ]);
    offline(&mut c, external);
    c
}

/// Finds the beat of a few clicks, which needs every part of the tool.
pub(crate) fn try_out(external: &Path, run: impl Fn(&mut Command) -> anyhow::Result<()>) -> anyhow::Result<()> {
    const RATE: usize = 44_100;
    let work = Work::new(external, "try")?;
    let (song, out) = (work.0.join("song.wav"), work.0.join("out"));
    let click = |i: usize| {
        let t = (i % (RATE / 2)) as f32 / RATE as f32;
        [(t * 6000.0).sin() * (-t * 60.0).exp() * 0.8; 2]
    };
    write_wav(&Clip { rate: RATE as u32, frames: (0..RATE * 10).map(click).collect() }, &song, false)?;
    let python = python(external).context("Python is missing")?;
    let model = external.join("models/mapperatorinator-v32");
    run(&mut command(&python, &external.join("mapperatorinator"), &model, external, &song, &out))?;
    anyhow::ensure!(std::fs::read_dir(&out).is_ok_and(|mut d| d.next().is_some()), "It found nothing");
    Ok(())
}

/// All models are installed locally, so nothing has to be looked up.
fn offline(c: &mut Command, external: &Path) {
    let cache = external.join("cache");
    c.env("HF_HOME", cache.join("huggingface")).env("TORCH_HOME", cache.join("torch"));
    c.envs([
        ("HF_HUB_OFFLINE", "1"),
        ("TRANSFORMERS_OFFLINE", "1"),
        ("HF_HUB_DISABLE_TELEMETRY", "1"),
        ("WANDB_MODE", "disabled"),
        ("PYTHONUTF8", "1"),
        ("PYTHONUNBUFFERED", "1"),
        // Ends with the real error instead of a hint.
        ("HYDRA_FULL_ERROR", "1"),
    ]);
}
