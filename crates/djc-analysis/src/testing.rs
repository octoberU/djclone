use djc_audio::Clip;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};

const RATE: u32 = 48_000;

/// Xorshift random numbers, 0 to 1.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn noise(seconds: f64, seed: u64) -> Clip {
    let mut dice = Dice(seed);
    Clip { rate: RATE, frames: (0..(seconds * RATE as f64) as usize).map(|_| [dice.roll() as f32 - 0.5; 2]).collect() }
}

/// Adds a sound to a recording. `sound` gets the seconds since its start.
fn add(clip: &mut Clip, at: f64, length: f64, mut sound: impl FnMut(f32) -> f32) {
    let from = (at * RATE as f64).round() as usize;
    for (i, f) in clip.frames.iter_mut().skip(from).take((length * RATE as f64) as usize).enumerate() {
        let v = sound(i as f32 / RATE as f32);
        *f = [f[0] + v, f[1] + v];
    }
}

/// A metronome: short beeps, higher on the first beat of each bar.
pub fn clicks(bpm: f64, offset: f64, seconds: f64) -> Clip {
    let mut clip = Clip { rate: RATE, frames: vec![[0.0; 2]; (seconds * RATE as f64) as usize] };
    let beat = 60.0 / bpm;
    for i in 0..((seconds - offset) / beat) as usize {
        let hz = if i % 4 == 0 { 1500.0 } else { 1000.0 };
        add(&mut clip, offset + i as f64 * beat, 0.03, |t| 0.5 * (TAU * hz * t).sin() * (-t * 150.0).exp());
    }
    clip
}

/// Drums and chords with a known tempo and start.
pub fn band(bpm: f64, offset: f64) -> Clip {
    let mut clip = Clip { rate: RATE, frames: vec![[0.0; 2]; RATE as usize * 70] };
    let mut dice = Dice(7);
    let beat = 60.0 / bpm;
    for i in 0..(66.0 / beat) as usize {
        let at = offset + i as f64 * beat;
        if i % 2 == 0 {
            let loud = if i % 4 == 0 { 0.5 } else { 0.4 };
            add(&mut clip, at, 0.3, |t| {
                loud * (TAU * (50.0 * t + 4.0 * (1.0 - (-t * 40.0).exp()))).sin() * (-t * 12.0).exp()
            });
        } else {
            add(&mut clip, at, 0.15, |t| 0.3 * (dice.roll() as f32 - 0.5) * (-t * 25.0).exp());
        }
        add(&mut clip, at + beat / 2.0, 0.05, |t| 0.1 * (dice.roll() as f32 - 0.5) * (-t * 80.0).exp());
        // The chord changes with the bar, which marks the downbeat.
        let root = [110.0, 164.8, 130.8, 196.0][i / 4 % 4];
        add(&mut clip, at, beat, |t| {
            0.05 * [1.0, 1.5, 2.0].iter().map(|k| (TAU * root * k * t).sin()).sum::<f32>() * (t * 50.0).min(1.0)
        });
    }
    clip
}

/// A sound file that is removed when dropped.
pub struct TempFile(PathBuf);

impl TempFile {
    pub fn new(name: &str, clip: &Clip) -> Self {
        let path = std::env::temp_dir().join(format!("djc-analysis-{}-{name}.wav", std::process::id()));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: clip.rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        clip.frames.iter().flatten().for_each(|v| w.write_sample(*v).unwrap());
        w.finalize().unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.0);
    }
}
