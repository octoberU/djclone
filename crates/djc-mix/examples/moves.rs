//! What assisted mapping hears in a song, and all moves in it as WAV files.
//!
//! `cargo run -p djc-mix --example moves -- SONG_FOLDER STEMS_A STEMS_B [OUT_FOLDER]`, with the folders of the stems in
//! `userdata/cache`.

use djc_core::Difficulty;
use djc_edit::Document;
use djc_edit::mix::Sound;
use djc_edit::moves::{Board, Move, stems};
use djc_mix::{Ears, Materials, listen, plan, wanted_with};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let doc = Document::open(&args[0])?;
    let project = doc.project();
    let files = |dir: &PathBuf| Some(["drums", "bass", "vocals", "other"].map(|n| dir.join(format!("{n}.clip"))));
    let wants = wanted_with(project, doc.dir(), &vec![files(&args[1]), files(&args[2])], stems().map(Sound::Song));
    let mut materials = Materials::new(std::env::temp_dir().join("djc-moves"));
    let begin = Instant::now();
    materials.finish(&wants);
    println!("loaded in {:?}", begin.elapsed());
    let begin = Instant::now();
    let ear = listen(project, &wants, &materials).expect("all stems are there").recv()?;
    println!("heard in {:?}", begin.elapsed());
    for v in stems() {
        println!("  song {} {:?}: level {:.3}", v.song, v.part, ear.0[v.song][v.part as usize - 1].level);
    }
    let begin = Instant::now();
    let board = Board::new(project, Arc::new(ear), 0).expect("two songs");
    println!("understood in {:?}, samples {:?}", begin.elapsed(), board.samples());
    println!("energy {:.2?}", board.energy);
    let mut before = vec![];
    for (i, s) in board.spots.iter().enumerate() {
        let list = board.suited(i, Difficulty::Expert, &before);
        println!("{i} {s:?}\n   {}", list[..8].iter().map(|m| m.name()).collect::<Vec<_>>().join(", "));
        before.push(list[0]);
    }
    for side in [0, 1] {
        let places = (0..board.samples()[side]).filter_map(|i| board.word(side, i));
        println!("samples {side}: {:?}", places.map(|w| w.1 as f32 / 16.0).collect::<Vec<_>>());
    }
    let begin = Instant::now();
    let mut worst = 0;
    for i in 0..board.spots.len() {
        for m in Move::ALL {
            let mut p = project.clone();
            board.make(i, m, [0; 2]).place(&mut p);
            for s in p.charts.values() {
                let mut c = (*s.chart).clone();
                c.notes.retain(|n| (board.spots[i].at..board.spots[i].end).contains(&n.tick));
                assert!(
                    djc_edit::notes::mistakes(&c).is_empty(),
                    "{} in {i}: {:?}",
                    m.name(),
                    djc_edit::notes::mistakes(&c)
                );
                worst = worst.max(c.notes.len());
                // Clips on red are samples, and each has to begin with a red note or under one.
                let rows = p.mix.iter().flat_map(|m| &m.rows).filter(|r| r.of.is_none() && !r.mute);
                for at in rows.flat_map(|r| &r.clips).map(|c| c.at) {
                    let red = c.notes.iter().filter(|n| n.lane == djc_core::Lane::Red);
                    let mut on = red.map(|n| n.tick..n.tick + n.kind.len().max(1));
                    let here = (board.spots[i].at..board.spots[i].end).contains(&at);
                    assert!(!here || on.any(|n| n.contains(&at)), "{} in {i}: a sample without a note", m.name());
                }
            }
        }
    }
    println!("made all in {:?}, at most {worst} notes", begin.elapsed());
    // How much louder a section gets, in dB.
    let level = |mix: &djc_edit::mix::Mix, spot: &djc_edit::moves::Spot| {
        let lanes = plan(mix, &wants, &materials, Ears::Game).bake();
        let place = |t| (mix.tempo().seconds(t) * 48_000.0) as usize;
        let sum = |f: usize| lanes.iter().filter_map(|l| l.get(f)).map(|l| l[0] + l[1]).sum::<f32>() / 2.0;
        let (a, z) = (place(spot.at), place(spot.end));
        10.0 * ((a..z).map(|f| sum(f).powi(2)).sum::<f32>() / (z - a) as f32).max(1e-12).log10()
    };
    for (i, spot) in board.spots.iter().enumerate() {
        let was = level(project.mix.as_ref().expect("it has one"), spot);
        let now = Move::ALL.map(|m| {
            let mut p = project.clone();
            board.make(i, m, [0; 2]).place(&mut p);
            level(p.mix.as_ref().expect("it has one"), spot) - was
        });
        println!("section {i} at {was:.1} dB: {now:+.1?}");
    }
    let Some(out) = args.get(3) else { return Ok(()) };
    std::fs::create_dir_all(out)?;
    for (n, m) in Move::ALL.into_iter().enumerate() {
        let i = 1 + n % (board.spots.len() - 2);
        let mut p = project.clone();
        board.make(i, m, [0; 2]).place(&mut p);
        let made = board.make(i, m, [0; 2]);
        let charts: Vec<_> = Difficulty::ALL.into_iter().map(|d| made.chart(d).clone()).collect();
        std::fs::write(out.join(format!("{n:02} {i}.json")), serde_json::to_string(&charts)?)?;
        let mix = p.mix.as_ref().unwrap();
        let lanes = plan(mix, &wants, &materials, Ears::Game).bake();
        let tempo = mix.tempo();
        let place = |t| (tempo.seconds(t) * 48_000.0) as usize;
        let (a, z) = (place(board.spots[i].at), place(board.spots[i].end));
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(out.join(format!("{n:02} {} in {i}.wav", m.name())), spec)?;
        for f in a..z {
            for c in 0..2 {
                let v: f32 = lanes.iter().filter_map(|l| l.get(f)).map(|l| l[c]).sum();
                w.write_sample((v * p.song.gain * 32_000.0).clamp(-32_000.0, 32_000.0) as i16)?;
            }
        }
        w.finalize()?;
    }
    Ok(())
}
