//! The original stereo pairs share one FMOD bank. Decode it once with vgmstream and
//! pipe PCM into the mixer. Only the compressed bank needs a temporary file.
use crate::Work;
use anyhow::{Context, Result, ensure};
use djc_audio::{Clip, Music};
use djc_platform::{Sha256, Tool, Web, allow_start};
use djc_song::{Archive, SampleCue, Source};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod source {
    pub const URL: &str = "https://github.com/vgmstream/vgmstream/releases/download/r2168/vgmstream-win64.zip";
    pub const SHA: &str = "692d45070852a35c1fa42726aa3c9de528e44eec925d37d99b1074256b99a229";
    pub const PROGRAM: &str = "vgmstream-cli.exe";
}
#[cfg(target_os = "linux")]
mod source {
    pub const URL: &str = "https://github.com/vgmstream/vgmstream/releases/download/r2168/vgmstream-linux.zip";
    pub const SHA: &str = "2dfdfddda68e0e36e62f20dc050a4e45f4bc3318c7efeadf8a063df646d57c84";
    pub const PROGRAM: &str = "vgmstream-cli";
}
use source::{PROGRAM, SHA, URL};

fn decoder(home: &Path) -> Result<PathBuf> {
    let folder = home.join("vgmstream-r2168");
    let exe = folder.join(PROGRAM);
    if exe.is_file() {
        return Ok(exe);
    }

    log::info!("Downloading vgmstream for disc playback");
    let web = Web::new()?;
    let reply = web.get(URL, 0)?;
    ensure!(reply.status == 200, "vgmstream download returned HTTP {}", reply.status);
    let mut bytes = Vec::new();
    reply.take(8 << 20).read_to_end(&mut bytes)?;
    let mut hash = Sha256::new()?;
    hash.add(&bytes)?;
    ensure!(hash.finish()? == SHA, "vgmstream download failed verification");

    let staging = Work::new(home, &format!("install-{}", std::process::id()))?;
    let zip = staging.0.join("decoder.zip");
    std::fs::write(&zip, bytes)?;
    let archive = Archive::open(&zip)?;
    let bin = staging.0.join("bin");
    std::fs::create_dir(&bin)?;
    for name in archive.names() {
        ensure!(Path::new(name).file_name().and_then(|x| x.to_str()) == Some(name), "invalid decoder filename");
        std::fs::write(bin.join(name), archive.read(name)?)?;
    }
    ensure!(bin.join(PROGRAM).is_file(), "missing decoder");
    allow_start(&bin.join(PROGRAM))?;
    if let Err(e) = std::fs::rename(&bin, &folder)
        && !exe.is_file()
    {
        return Err(e.into());
    }
    Ok(exe)
}

/// Limit memory while scrolling. The caller drops its token when a preview is no longer wanted.
pub fn disc_music(
    banks: [Option<Source>; 4],
    samples: Option<(Source, Vec<SampleCue>)>,
    gain: f32,
    padding: f64,
    rate: u32,
    preview: Option<f64>,
    wanted: &dyn Fn() -> bool,
) -> Result<Music> {
    static ONE: Mutex<()> = Mutex::new(());
    let _guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
    ensure!(wanted(), "cancelled");
    let home = djc_platform::local_data().context("there is no folder for the decoder")?.join("DJ Clone/decoders");
    let exe = decoder(&home).context("Disc playback needs vgmstream. Connect to the internet for the first play")?;
    ensure!(wanted(), "cancelled");
    let temp = Work::new(&home, &format!("playing-{}", std::process::id()))?;
    let path = temp.0.join("audio.fsb");
    let bank = banks[0].as_ref().context("missing DJ bank")?;
    let mut clips = decode(&exe, &path, bank, false, padding, preview, wanted)?;
    if let Some(backing) = &banks[3] {
        clips[3] = decode(&exe, &path, backing, true, padding, preview, wanted)?[3].take();
    }
    if preview.is_some() {
        let end = clips[0].as_ref().context("missing preview")?.seconds();
        // Some mixes give bar zero as the preview point, followed by a silent count-in.
        // Start all stems together at the earliest audible frame.
        let start = clips
            .iter()
            .flatten()
            .filter_map(|c| {
                c.frames.iter().position(|f| f[0].abs().max(f[1].abs()) > 0.001).map(|i| i as f64 / c.rate as f64)
            })
            .reduce(f64::min)
            .unwrap_or(0.0);
        let around = Some(((start - 0.05).max(0.0), end));
        return Ok(Music { stems: clips.map(|c| c.map(Arc::new)), gain, live: None, around });
    }
    if let Some((bank, cues)) = samples
        && !cues.is_empty()
        && wanted()
    {
        // Some discs have a cue without a matching sample. The main audio is still playable.
        if let Err(e) = add_samples(&exe, &path, &bank, cues, &mut clips, wanted) {
            log::warn!("freestyle audio: {e:#}");
        }
    }
    ensure!(wanted(), "cancelled");
    let stems = std::thread::scope(|scope| {
        let jobs = clips.map(|c| c.map(|clip| scope.spawn(move || Arc::new(clip.resampled(rate)))));
        let mut stems: [Option<Arc<Clip>>; 4] = Default::default();
        for (i, job) in jobs.into_iter().enumerate() {
            if let Some(job) = job {
                stems[i] = Some(job.join().map_err(|_| anyhow::anyhow!("disc resampling failed"))?);
            }
        }
        Ok::<_, anyhow::Error>(stems)
    })?;
    Ok(Music { stems, gain, live: None, around: None })
}

fn decode(
    exe: &Path,
    path: &Path,
    bank: &Source,
    guitar: bool,
    padding: f64,
    preview: Option<f64>,
    wanted: &dyn Fn() -> bool,
) -> Result<[Option<Clip>; 4]> {
    let bytes = bank.read()?;
    let mut command = Command::new(exe);
    command.args(["-i", "-p", "-W", "1"]);
    if let Some(at) = preview {
        // vgmstream seeks in source frames. Both PS3 games use 44.1 kHz banks.
        command.arg("-k").arg((((at + padding) * 44_100.0).round() as u64).to_string());
    }
    std::fs::write(path, bytes)?;
    let mut tool = Tool::start(
        command.arg("audio.fsb").current_dir(path.parent().unwrap()).stdout(Stdio::piped()).stderr(Stdio::null()),
    )?;
    let pipe = tool.child.stdout.take().context("missing decoder output")?;
    let mut wave =
        hound::WavReader::new(BufReader::with_capacity(128 << 10, pipe)).context("unsupported disc audio")?;
    let spec = wave.spec();
    let rate = spec.sample_rate;
    let frames = wave.duration() as usize;
    let channels = if guitar { 4 } else { 6 };
    ensure!(
        spec.channels == channels
            && spec.bits_per_sample == 16
            && matches!(rate, 44100 | 48000)
            && (1..=rate as usize * 600).contains(&frames),
        "unexpected disc audio format"
    );
    let take = if preview.is_some() { frames.min(16 * rate as usize) } else { frames };
    let mut clips: [Option<Clip>; 4] =
        std::array::from_fn(|i| ((i == 3) == guitar).then(|| Clip { rate, frames: Vec::with_capacity(take) }));
    let mut samples = wave.samples::<i16>();
    let mut pair = || -> Result<[f32; 2]> {
        let mut sample = || -> Result<f32> { Ok(samples.next().context("truncated disc audio")?? as f32 / 32768.0) };
        Ok([sample()?, sample()?])
    };
    // Samples of the padding, which a preview has skipped already.
    let skip = if preview.is_some() { 0 } else { (padding * rate as f64).round() as usize };
    for i in 0..take {
        if i % 16384 == 0 {
            ensure!(wanted(), "cancelled");
        }
        if i < skip {
            for _ in 0..channels / 2 {
                pair()?;
            }
            continue;
        }
        if guitar {
            let (a, b) = (pair()?, pair()?);
            clips[3].as_mut().unwrap().frames.push([a[0] + b[0], a[1] + b[1]]);
        } else {
            // Bank order is green, blue, red. Music uses green, red, blue.
            for lane in [0, 2, 1] {
                clips[lane].as_mut().unwrap().frames.push(pair()?);
            }
        }
    }
    // A preview only consumes part of stdout. Dropping Tool stops and reaps the decoder.
    if take == frames {
        ensure!(tool.child.wait()?.success(), "could not decode disc audio");
    }
    Ok(clips)
}

/// The existing sampler plays the start of each red zone on demand. Put those sounds
/// on the timeline for gameplay only. Green and blue zones feed the platter instead.
fn add_samples(
    exe: &Path,
    path: &Path,
    bank: &Source,
    mut cues: Vec<SampleCue>,
    clips: &mut [Option<Clip>; 4],
    wanted: &dyn Fn() -> bool,
) -> Result<()> {
    let bytes = bank.read()?;
    ensure!(bytes.starts_with(b"FSB4") && bytes.len() >= 8, "unknown sample bank");
    let count = u32::from_le_bytes(bytes[4..8].try_into()?);
    ensure!(count <= 128, "too many samples");
    std::fs::write(path, bytes)?;
    cues.sort_by_key(|c| c.index);
    for group in cues.chunk_by(|a, b| a.index == b.index) {
        ensure!(wanted(), "cancelled");
        let index = group[0].index;
        if index >= count {
            continue;
        }
        let mut tool = Tool::start(
            Command::new(exe)
                .args(["-i", "-p", "-s", &(index + 1).to_string(), "audio.fsb"])
                .current_dir(path.parent().unwrap())
                .stdout(Stdio::piped())
                .stderr(Stdio::null()),
        )?;
        let mut wave = Vec::new();
        tool.child.stdout.take().context("missing sample output")?.take(8 << 20).read_to_end(&mut wave)?;
        ensure!(wave.len() < 8 << 20 && tool.child.wait()?.success(), "could not read freestyle sample");
        let sample = Clip::decode(wave, "wav")?.resampled(clips[0].as_ref().unwrap().rate);
        for cue in group {
            let Some(Some(lane)) = clips.get_mut(cue.lane) else { continue };
            let start = (cue.start * lane.rate as f64).round() as usize;
            let end = ((cue.end * lane.rate as f64).round() as usize).min(lane.frames.len());
            if let Some(zone) = lane.frames.get_mut(start..end) {
                for (frame, sound) in zone.iter_mut().zip(&sample.frames) {
                    frame[0] += sound[0];
                    frame[1] += sound[1];
                }
            }
        }
    }
    Ok(())
}
