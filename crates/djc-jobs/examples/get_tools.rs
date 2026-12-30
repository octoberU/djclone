//! Downloads the tools into `ROOT/external`, to test the list of files: `get_tools ROOT [Rtx50|Rtx|Gtx|Radeon|DirectMl]`
//! `get_tools ROOT remove` deletes them again. `get_tools check` asks whether every file is still online.
use djc_jobs::{Kit, Phase, Tools, check_sources, need, setup};
use std::path::Path;
use std::time::{Duration, Instant};

fn main() {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "check") {
        let problems = check_sources().unwrap();
        return println!("{} problems\n{}", problems.len(), problems.join("\n"));
    }
    let root = Path::new(args.first().expect("usage: get_tools ROOT [KIT|remove]"));
    std::fs::create_dir_all(root.join("external")).unwrap();
    let tools = Tools::find(root);
    let name = args.get(1).cloned().unwrap_or_default();
    let kit = Kit::ALL.iter().copied().find(|k| format!("{k:?}") == name).unwrap_or_else(|| setup().kit(&tools));
    println!("{kit:?}: {:?}", need(&tools, kit));
    if name == "remove" {
        setup().remove(&tools)
    } else {
        setup().start(&tools, kit)
    }
    let (start, mut last) = (Instant::now(), Instant::now());
    let mut phase = Phase::Idle;
    while setup().busy() {
        let s = setup().status();
        let changed = std::mem::discriminant(&s.phase) != std::mem::discriminant(&phase);
        if changed || last.elapsed() > Duration::from_secs(5) {
            let mb = |b: u64| b / 1_000_000;
            let t = start.elapsed().as_secs_f32();
            println!("{t:6.1} s  {:?}  {} of {} MB  {:.0} MB/s", s.phase, mb(s.done), mb(s.total), s.speed / 1e6);
            (phase, last) = (s.phase, Instant::now());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("{:.1} s  {:?}", start.elapsed().as_secs_f32(), setup().status().phase);
    println!("beats: {}, stems: {}", tools.finds_beats(), tools.splits_songs());
}
