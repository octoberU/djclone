use crate::autochart::{self, Plan};
use anyhow::{Context, Result};
use djc_core::{Difficulty, TempoMap};
use djc_song::{ChartRef, SONG_VERSION, Song, SongFile, Stems, Track, write_json};
use std::path::Path;

pub struct Package<'a> {
    pub id: &'a str,
    pub tracks: Vec<Track>,
    pub charter: &'a str,
    pub genre: &'a str,
    pub tempo: TempoMap,
    pub gain: f32,
    pub preview: f64,
    /// Green, red, blue, backing.
    pub stems: [Vec<[f32; 2]>; 4],
    pub rate: u32,
    pub plan: &'a Plan,
}

pub fn write(songs: &Path, p: Package) -> Result<Song> {
    let dir = songs.join(p.id);
    std::fs::create_dir_all(&dir).with_context(|| format!("could not create {}", dir.display()))?;
    let mut audio = Stems::default();
    std::thread::scope(|s| -> Result<()> {
        let mut jobs = vec![];
        for (i, name) in ["green", "red", "blue", "backing"].into_iter().enumerate() {
            let file = format!("{name}.wav");
            let path = dir.join(&file);
            audio.set(djc_core::Lane::ALL.get(i).copied(), file);
            let frames = &p.stems[i];
            jobs.push(s.spawn(move || write_wav(&path, frames, p.rate)));
        }
        jobs.into_iter().try_for_each(|j| j.join().expect("writer thread panicked"))
    })?;
    let bpm = p.tempo.changes[0].bpm;
    let mut charts = std::collections::BTreeMap::new();
    for d in Difficulty::ALL {
        let chart = autochart::build(p.plan, d);
        chart.validate().map_err(|e| anyhow::anyhow!("{d:?} chart: {e}"))?;
        let file = format!("{d:?}.json").to_lowercase();
        write_json(&dir.join(&file), &chart)?;
        charts.insert(d, ChartRef { file, level: autochart::level(&chart, bpm) });
    }
    let song = SongFile {
        version: SONG_VERSION,
        title: String::new(),
        tracks: p.tracks,
        charter: p.charter.into(),
        genre: p.genre.into(),
        tempo: p.tempo,
        audio,
        gain: p.gain,
        preview: p.preview,
        length: p.stems[0].len() as f64 / p.rate as f64,
        charts,
    };
    // Written last, so an interrupted run does not leave a broken song.
    write_json(&dir.join("song.json"), &song)?;
    Ok(Song::open(&dir)?)
}

fn write_wav(path: &Path, frames: &[[f32; 2]], rate: u32) -> Result<()> {
    let spec =
        hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).with_context(|| format!("could not write {}", path.display()))?;
    for f in frames {
        for v in f {
            w.write_sample((v * 32767.0).round().clamp(-32768.0, 32767.0) as i16)?;
        }
    }
    Ok(w.finalize()?)
}
