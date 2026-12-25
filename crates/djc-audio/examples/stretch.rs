//! Changes the speed of a recording: `stretch IN OUT.wav SPEED [SEMITONES | record]`
use djc_audio::*;
use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, speed, how @ ..] = &args[..] else {
        anyhow::bail!("usage: stretch IN OUT.wav SPEED [SEMITONES | record]")
    };
    let clip = Clip::load(Path::new(input))?;
    let knots = [(0.0, 0.0), (clip.seconds(), clip.seconds() / speed.parse::<f64>()?)];
    let start = Instant::now();
    let out = match how.first().map(String::as_str) {
        Some("record") => respeed(&clip, &knots, 48_000),
        key => stretch(&clip, &knots, key.map_or(Ok(0), str::parse)?, 48_000, &false.into()).expect("nothing stops it"),
    };
    println!("{:.0} s of sound in {:.2} s", out.seconds(), start.elapsed().as_secs_f32());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: out.rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(output, spec)?;
    out.frames.iter().flatten().try_for_each(|v| w.write_sample(*v))?;
    Ok(w.finalize()?)
}
