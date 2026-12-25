//! Creates songs from audio files.

use crate::package::{Package, write};
use crate::plan::plan;
use anyhow::{Context, Result, bail};
use djc_analysis::{Beat, Onsets, find_beat, loudness_gain, split};
use djc_audio::Clip;
use djc_core::TempoMap;
use djc_song::{Track, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Metadata of a recording, read from `<name>.json` next to the audio file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Info {
    pub title: String,
    /// The composer, shown while the song plays.
    pub artist: String,
    /// URL of the page it came from.
    pub source: String,
    pub license: String,
    pub genre: String,
    /// Only needed if the detected beat is wrong.
    pub bpm: Option<f64>,
    /// Seconds from the start of the file to the first beat of a bar.
    pub first_beat: Option<f64>,
}

const AUDIO: [&str; 5] = ["mp3", "wav", "flac", "ogg", "oga"];

pub fn folder(dir: &Path, songs: &Path) -> Result<()> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("could not open {}", dir.display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| AUDIO.iter().any(|a| e.eq_ignore_ascii_case(a))))
        .collect();
    files.sort();
    if files.is_empty() {
        println!("No audio files in {}. See the README there.", dir.display());
        return Ok(());
    }
    let mut failed = 0;
    // Decoded songs are large, so only four at a time.
    for group in files.chunks(4) {
        let results = std::thread::scope(|s| {
            let jobs: Vec<_> = group.iter().map(|f| s.spawn(move || one(f, songs, false))).collect();
            jobs.into_iter().map(|j| j.join().expect("import thread panicked")).collect::<Vec<_>>()
        });
        for (f, result) in group.iter().zip(results) {
            if let Err(e) = result {
                failed += 1;
                println!("{}: {e:#}", f.file_name().unwrap_or_default().to_string_lossy());
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} files need attention", files.len());
    }
    Ok(())
}

/// `again` replaces the song if it exists, but never one that was opened in the editor.
pub fn one(file: &Path, songs: &Path, again: bool) -> Result<()> {
    let sidecar = file.with_extension("json");
    let stem = file.file_stem().context("the file has no name")?.to_string_lossy().replace('_', " ");
    if !sidecar.exists() {
        let info = Info { title: stem, ..Default::default() };
        write_json(&sidecar, &info)?;
        bail!("composer needed. Fill in title, artist and source in {}, then import again", sidecar.display());
    }
    let info: Info = read_json(&sidecar)?;
    if info.title.trim().is_empty() || info.artist.trim().is_empty() {
        bail!("title and artist must be filled in, in {}", sidecar.display());
    }
    if info.bpm.is_some_and(|b| !(40.0..=300.0).contains(&b)) {
        bail!("bpm must be between 40 and 300");
    }
    let clip = Clip::load(file)?;
    if clip.seconds() < 20.0 {
        bail!("too short to chart ({:.0} seconds)", clip.seconds());
    }
    let id = slug(&format!("{} {}", info.title, info.artist), &clip);
    let dir = songs.join(&id);
    if dir.join("project.json").exists() {
        bail!("{id} was edited since. Delete or rename its folder to import it again");
    }
    if dir.exists() && !again {
        println!("{id}: already imported");
        return Ok(());
    }
    let onsets = Onsets::new(&clip);
    let mut beat = find_beat(&onsets, info.bpm);
    if let Some(t) = info.first_beat {
        beat.offset = t;
    }
    let plan = plan(&onsets, beat);
    if plan.bars < 12 {
        bail!("too short to chart ({} bars)", plan.bars);
    }
    let bar = 240.0 / beat.bpm;
    let song = write(
        songs,
        Package {
            id: &id,
            tracks: vec![Track { title: info.title, artist: info.artist, source: info.source, license: info.license }],
            charter: "Automatic",
            genre: &info.genre,
            tempo: TempoMap::constant(beat.bpm, beat.offset),
            gain: loudness_gain(&clip),
            preview: beat.offset + bar * loudest_bars(&clip, beat, plan.bars) as f64,
            stems: stems(&clip),
            rate: clip.rate,
            plan: &plan,
        },
    )?;
    let sure = if beat.clarity > 1.3 {
        ""
    } else {
        "  The beat is unclear: check it, and set bpm or first_beat if it is off."
    };
    println!("{}: {:.2} BPM, first bar at {:.3} s{sure}", song.file.title(), beat.bpm, beat.offset);
    Ok(())
}

/// A quarter of the recording always plays, and the rest is split over the lanes by frequency. All lanes together add
/// up to the original.
fn stems(clip: &Clip) -> [Vec<[f32; 2]>; 4] {
    const ALWAYS: f32 = 0.25;
    let scale = |mut v: Vec<[f32; 2]>, k: f32| {
        v.iter_mut().flatten().for_each(|x| *x *= k);
        v
    };
    let [low, mid, high] = split(clip);
    let lane = |v| scale(v, 1.0 - ALWAYS);
    [lane(low), lane(mid), lane(high), scale(clip.frames.clone(), ALWAYS)]
}

/// First bar of the loudest eight, for the preview.
fn loudest_bars(clip: &Clip, beat: Beat, bars: i32) -> i32 {
    let bar = 240.0 / beat.bpm * clip.rate as f64;
    let start = beat.offset * clip.rate as f64;
    let power = |b: i32| {
        let from = (start + b as f64 * bar) as usize;
        let to = ((start + (b + 8) as f64 * bar) as usize).min(clip.frames.len());
        clip.frames.get(from..to).unwrap_or(&[]).iter().step_by(16).map(|f| f[0] * f[0]).sum::<f32>()
    };
    (0..bars - 7).step_by(4).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap_or(0)
}

/// Folder name. Titles with non-Latin letters get a hash of the audio appended, to keep them distinct.
fn slug(text: &str, clip: &Clip) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if text.chars().filter(|c| c.is_alphabetic() && !c.is_ascii()).count() > 0 || out.is_empty() {
        let hash = clip
            .frames
            .iter()
            .step_by(101)
            .fold(0xcbf2_9ce4_8422_2325u64, |h, f| (h ^ f[0].to_bits() as u64).wrapping_mul(0x100_0000_01b3));
        return format!("{out}{}{:08x}", if out.is_empty() { "track-" } else { "-" }, hash as u32);
    }
    out.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_are_safe_and_distinct() {
        let clip = |v: f32| Clip { rate: 48_000, frames: vec![[v; 2]; 500] };
        assert_eq!(slug("8-bit Aggressive1 / A.B", &clip(0.1)), "8-bit-aggressive1-a-b");
        assert_ne!(slug("夏の三角形", &clip(0.1)), slug("夏の三角形", &clip(0.2)));
        assert!(slug("../..", &clip(0.1)).starts_with("track-"));
    }
}
