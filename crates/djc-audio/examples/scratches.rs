//! Writes a WAV file with a hand on one lane of a song, to listen to scratches without playing.
//!
//! `cargo run --release -p djc-audio --example scratches -- SONG_FOLDER LANE FROM SECONDS HAND.txt OUT.wav [solo]`
//!
//! Each line of `HAND.txt` is a time in seconds from the start and the speed of the record, or `-` to let go.

use djc_audio::mixer::{Command, Mixer};
use djc_audio::{Clip, Music};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

const RATE: u32 = 48_000;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, lane, from, seconds, hand, out, solo @ ..] = &args[..] else {
        anyhow::bail!("SONG_FOLDER LANE FROM SECONDS HAND.txt OUT.wav [solo]")
    };
    let (lane, from, seconds): (usize, f64, f64) = (lane.parse()?, from.parse()?, seconds.parse()?);
    let mut stems = [None, None, None, None];
    for (i, name) in ["green", "red", "blue", "backing"].iter().enumerate() {
        let path = Path::new(folder).join(format!("{name}.wav"));
        if path.exists() && (solo.is_empty() || i == lane) {
            stems[i] = Some(Arc::new(Clip::load(&path)?.resampled(RATE)));
        }
    }
    let text = std::fs::read_to_string(hand)?;
    let mut moves = text
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(t, v)| (t.parse::<f64>().unwrap_or(0.0), v.trim().parse::<f32>().ok()))
        .peekable();

    let (mut tx, rx) = rtrb::RingBuffer::new(256);
    let (trash, _bin) = rtrb::RingBuffer::new(256);
    let mut mixer = Mixer::new(RATE, rx, trash);
    let music = Arc::new(Music { gain: 0.85, stems, ..Default::default() });
    _ = tx.push(Command::Play { id: 1, music, at: from, fade: 0.01 });
    let mut sound: Vec<[f32; 2]> = vec![];
    // Blocks as short as those of the real output.
    let mut block = [[0f32; 2]; 144];
    while (sound.len() as f64) < seconds * RATE as f64 {
        let t = sound.len() as f64 / RATE as f64;
        while let Some((_, speed)) = moves.next_if(|m| m.0 <= t) {
            _ = tx.push(Command::Scratch { stem: lane, speed });
        }
        mixer.render(&mut block, 0);
        sound.extend(block);
    }

    let bytes = sound.len() as u32 * 8;
    let mut w = std::io::BufWriter::new(std::fs::File::create(out)?);
    w.write_all(b"RIFF")?;
    w.write_all(&(bytes + 36).to_le_bytes())?;
    w.write_all(b"WAVEfmt \x10\0\0\0\x03\0\x02\0")?;
    w.write_all(&RATE.to_le_bytes())?;
    w.write_all(&(RATE * 8).to_le_bytes())?;
    w.write_all(b"\x08\0\x20\0data")?;
    w.write_all(&bytes.to_le_bytes())?;
    for s in sound.iter().flatten() {
        w.write_all(&s.to_le_bytes())?;
    }
    Ok(())
}
