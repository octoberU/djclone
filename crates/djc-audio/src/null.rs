//! A device without sound that runs on the host clock.

use crate::engine::{OutputInfo, Publisher, Shared};
use crate::mixer::Mixer;
use std::sync::atomic::Ordering;
use std::sync::mpsc::SyncSender;

pub(crate) fn run(mut mixer: Mixer, shared: std::sync::Arc<Shared>, ready: SyncSender<u32>) {
    const RATE: f64 = 48_000.0;
    const BLOCK: usize = 240;
    *shared.info.lock().unwrap() =
        OutputInfo { description: "Silent".into(), rate: RATE as u32, period_ms: 5.0, ..Default::default() };
    _ = ready.send(RATE as u32);
    let timer = djc_platform::PreciseTimer::new();
    let start = djc_platform::host_time();
    let mut out = [[0f32; 2]; BLOCK];
    let (mut frame, mut publisher) = (0u64, Publisher::new());
    while !shared.stop.load(Ordering::Relaxed) {
        let now = djc_platform::host_time();
        let played = (now - start) * RATE;
        while (frame as f64) < played + BLOCK as f64 {
            publisher.anchor(mixer.render(&mut out, frame));
            if let Some(tape) = &mut *shared.tape.lock().unwrap() {
                tape.extend_from_slice(&out);
            }
            frame += BLOCK as u64;
        }
        publisher.flush(&shared, now, played, RATE);
        timer.sleep(0.002);
    }
}
