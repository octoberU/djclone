//! Runs the timing and stem tools on some songs: `tools ROOT SONG...`
use djc_jobs::{Job, Tools, stems, timing};
use std::path::Path;
use std::time::{Duration, Instant};

fn follow<T: std::fmt::Debug>(name: &str, job: Job<T>) {
    let start = Instant::now();
    let mut last = "";
    loop {
        if job.stage() != last {
            last = job.stage();
            println!("{name} {:5.1} s {:3.0}% {last}", start.elapsed().as_secs_f32(), job.part() * 100.0);
        }
        if let Some(result) = job.poll() {
            return println!("{name} {:5.1} s {result:?}", start.elapsed().as_secs_f32());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn main() {
    env_logger::init();
    let mut args = std::env::args().skip(1);
    let tools = Tools::find(Path::new(&args.next().expect("usage: tools ROOT SONG...")));
    std::thread::scope(|s| {
        for song in args {
            let (a, b) = (timing(&tools, Path::new(&song)), stems(&tools, Path::new(&song)));
            s.spawn(|| follow("timing", a));
            s.spawn(|| follow("stems ", b));
        }
    });
}
