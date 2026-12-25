//! Prints the tempo map made from the timing points of a beatmap: `timing SONG FILE.osu`
use djc_analysis::{read_points, tidy};
use djc_audio::Clip;
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, song, osu] = &args[..] else { anyhow::bail!("usage: timing SONG FILE.osu") };
    let points = read_points(&std::fs::read_to_string(osu)?);
    match tidy(&points, &Clip::load(Path::new(song))?) {
        Some(t) => println!(
            "offset {:.4}\nunsure {:?}\nchanges {:?}",
            t.tempo.offset,
            t.unsure,
            t.tempo.changes.iter().map(|c| (c.tick, c.bpm)).collect::<Vec<_>>()
        ),
        None => println!("nothing"),
    }
    Ok(())
}
