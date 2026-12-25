use crate::Want;
use djc_audio::Clip;
use djc_core::TempoMap;
use djc_edit::mix::{Fit, Part, Sound, Voice};
use djc_edit::{Document, NewSong, NewSource, Project, Timed};
use std::path::{Path, PathBuf};

pub struct Temp(PathBuf);

impl Temp {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("djc-mix-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 20 seconds of short clicks, with the first bar at 0.5 s.
fn clicks(path: &Path, bpm: f64) {
    let mut frames = vec![[0.0f32; 2]; 48_000 * 20];
    for beat in 0.. {
        let at = ((0.5 + beat as f64 * 60.0 / bpm) * 48_000.0) as usize;
        if at + 2000 > frames.len() {
            break;
        }
        for i in 0..2000 {
            frames[at + i] = [(i as f32 * 0.2).sin() * (-(i as f32) / 300.0).exp() * 0.8; 2];
        }
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    Clip { rate: 48_000, frames }.frames.iter().flatten().for_each(|v| w.write_sample((v * 32767.0) as i16).unwrap());
    w.finalize().unwrap();
}

/// A new song from two recordings with known tempos, and its folder.
pub fn mixed(t: &Temp, a: f64, b: f64) -> (Project, PathBuf) {
    let sources = [("a", a), ("b", b)].map(|(name, bpm)| {
        let audio = t.0.join(format!("{name}.wav"));
        clicks(&audio, bpm);
        NewSource {
            audio,
            title: name.into(),
            artist: name.into(),
            tempo: TempoMap::constant(bpm, 0.5),
            length: 20.0,
            timed: Timed::Tool,
            unsure: vec![],
        }
    });
    let doc =
        Document::create(&t.0.join("songs"), NewSong { sources: sources.into(), charter: String::new() }).unwrap();
    (doc.project().clone(), doc.dir().to_path_buf())
}

pub fn want() -> Want {
    Want {
        sound: Sound::Song(Voice { song: 0, part: Part::Full }),
        file: "x.wav".into(),
        level: None,
        fit: Fit { knots: vec![(0.0, 0.0), (1.0, 1.0)], first_bar: 0.0 },
        keep_pitch: true,
        semitones: 0,
    }
}
