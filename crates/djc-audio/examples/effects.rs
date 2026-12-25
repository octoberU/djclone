//! Writes a WAV file with every effect of the dial on the same bars of a song: one bar clean, then four bars with the
//! dial turning back and forth.
//!
//! `cargo run --release -p djc-audio --example effects -- SONG_FOLDER BPM FIRST_BAR OUT.wav`

use djc_audio::mixer::{Command, Mixer};
use djc_audio::{Clip, EffectSetup, Music};
use djc_core::Effect;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

const RATE: u32 = 48_000;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, bpm, bar, out] = &args[..] else { anyhow::bail!("SONG_FOLDER BPM FIRST_BAR OUT.wav") };
    let beat = 60.0 / bpm.parse::<f64>()?;
    let from = bar.parse::<f64>()? * 4.0 * beat;
    let stem = |name: &str| {
        ["wav", "ogg"]
            .iter()
            .map(|e| Path::new(folder).join(format!("{name}.{e}")))
            .find(|p| p.exists())
            .map(|p| Clip::load(&p).map(Arc::new))
            .transpose()
    };
    let music = Arc::new(Music {
        gain: 1.0,
        stems: [stem("green")?, stem("red")?, stem("blue")?, stem("backing")?],
        ..Default::default()
    });

    let mut sound: Vec<[f32; 2]> = vec![];
    for effect in Effect::ALL {
        let (mut tx, rx) = rtrb::RingBuffer::new(256);
        let (trash, _bin) = rtrb::RingBuffer::new(256);
        let mut mixer = Mixer::new(RATE, rx, trash);
        _ = tx.push(Command::Play { id: 1, music: music.clone(), at: from, fade: 0.0 });
        let zone = from + 4.0 * beat;
        println!("{:6.1} s  {}", sound.len() as f64 / RATE as f64 + 4.0 * beat, effect.name());
        let mut started = false;
        let mut block = [[0f32; 2]; 480];
        let mut t = from;
        while t < zone + 16.0 * beat {
            if t >= zone {
                if !started {
                    started = true;
                    _ = tx.push(Command::Effect(Some(EffectSetup { effect, stems: [true; 4], grid: zone, beat })));
                }
                _ = tx.push(Command::Dial((((t - zone) / (8.0 * beat) * std::f64::consts::TAU).sin() * 1.1) as f32));
            }
            mixer.render(&mut block, 0);
            sound.extend(block);
            t += block.len() as f64 / RATE as f64;
        }
    }

    let bytes = sound.len() as u32 * 4;
    let mut w = std::io::BufWriter::new(std::fs::File::create(out)?);
    w.write_all(b"RIFF")?;
    w.write_all(&(bytes + 36).to_le_bytes())?;
    w.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x02\0")?;
    w.write_all(&RATE.to_le_bytes())?;
    w.write_all(&(RATE * 4).to_le_bytes())?;
    w.write_all(b"\x04\0\x10\0data")?;
    w.write_all(&bytes.to_le_bytes())?;
    for s in sound.iter().flatten() {
        w.write_all(&((s * 32_767.0) as i16).to_le_bytes())?;
    }
    Ok(())
}
