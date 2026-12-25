//! Prints the results of `listen` for audio files, and how long it takes.

use djc_analysis::{Waveform, listen};
use djc_audio::Clip;
use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    for file in std::env::args().skip(1) {
        let start = Instant::now();
        let heard = listen(Path::new(&file), &|p| {
            println!("  {:3.0}% after {:.2} s", p * 100.0, start.elapsed().as_secs_f32())
        })?;
        println!("{file}: {heard:?}");
        let clip = Clip::load(Path::new(&file))?;
        let start = Instant::now();
        let wave = Waveform::new(&clip);
        println!("  waveform of {:.0} s made in {:.1} ms", wave.seconds(), start.elapsed().as_secs_f32() * 1000.0);
        let (start, mut sum) = (Instant::now(), 0.0);
        for i in 0..1_000_000 {
            let from = wave.seconds() * (i % 997) as f64 / 997.0;
            sum += wave.range(from, from + 0.001 * 1.013f64.powi(i % 1000)).1;
        }
        println!("  {:.0} ns per range ({:.2})", start.elapsed().as_secs_f32() * 1000.0, sum / 1e6);
    }
    Ok(())
}
