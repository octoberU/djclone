//! Plays silence on the real output device and prints its timing. `--exclusive` for exclusive mode.
use djc_audio::*;
use std::sync::Arc;

fn main() {
    let backend = if std::env::args().any(|a| a == "--exclusive") { Backend::Exclusive } else { Backend::Shared };
    let mut engine = AudioEngine::new(backend);
    let mut music = Music { gain: 0.0, ..Default::default() };
    music.stems[0] =
        Some(Arc::new(Clip { rate: engine.sample_rate(), frames: vec![[0.0; 2]; engine.sample_rate() as usize * 10] }));
    engine.play(Arc::new(music), -0.5, 0.0);
    let start = djc_platform::host_time();
    let (mut base, mut worst, mut last, mut backwards, mut jump) = (None, 0f64, f64::MIN, 0, 0f64);
    while djc_platform::host_time() - start < 5.0 {
        std::thread::sleep(std::time::Duration::from_millis(4));
        engine.update();
        let now = djc_platform::host_time();
        if !engine.clock().running() {
            continue;
        }
        let song = engine.clock().at(now);
        backwards += (song < last) as u32;
        jump = jump.max(last - song);
        last = song;
        if now - start > 1.0 {
            let offset = song - now;
            worst = worst.max((offset - *base.get_or_insert(offset)).abs());
        }
    }
    println!("{:#?}", engine.info());
    println!(
        "clock jitter {:.3} ms, wander over 4 s {:.3} ms, backward steps {backwards} of up to {:.3} ms",
        engine.clock().jitter() * 1e3,
        worst * 1e3,
        jump * 1e3
    );
}
