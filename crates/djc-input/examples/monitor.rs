//! Prints what the turntable sends: `cargo run -p djc-input --example monitor -- [SECONDS]`.

use djc_input::{InputConfig, InputSystem, Kind};
use std::time::{Duration, Instant};

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let mut input = InputSystem::new(InputConfig::default());
    input.set_focused(false);
    let start = Instant::now();
    let (mut fader, mut dial, mut status) = (9.0f32, 9.0f32, start);
    while start.elapsed().as_secs_f64() < seconds {
        while let Some(e) = input.next_event() {
            // The fader and dial always jitter a little.
            let show = match e.kind {
                Kind::Fader { position, .. } => {
                    (position - fader).abs() > 0.03 && {
                        fader = position;
                        true
                    }
                }
                Kind::Effects(v) => {
                    (v - dial).abs() > 0.03 && {
                        dial = v;
                        true
                    }
                }
                _ => true,
            };
            if show {
                println!("{:10.4} {:?} {:?}", e.time, e.source, e.kind);
            }
        }
        if status.elapsed().as_secs_f64() > 2.0 {
            status = Instant::now();
            println!("{:?}", input.snapshot());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
