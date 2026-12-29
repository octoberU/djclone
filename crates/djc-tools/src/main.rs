//! Command line tools: create and check songs, build the release.

mod autochart;
mod dist;
mod import;
mod licenses;
mod package;
mod plan;
mod private;
mod sounds;
mod synth;
mod try_update;

use anyhow::{Context, Result, bail};
use djc_core::{Difficulty, Rules, Session, TempoMap, perfect_run};
use djc_song::{Library, Track};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const HELP: &str = "djc-tools demo              make the demo songs
djc-tools import [FILE...]  make songs from audio files (default: everything in import/)
djc-tools beat FILE...      list likely tempos, for songs whose beat is unclear
djc-tools check             check every song and chart
djc-tools dist              build the game for players: a zip file and a folder in dist/
djc-tools try-update        build two versions, to update one to the other without GitHub
djc-tools sounds            pack the folder sounds/ into assets/sounds.bin
djc-tools private           check that nothing in the project gives away who you are
Run it in the project folder.";

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let songs = Path::new("songs");
    let files: Vec<PathBuf> = args.map(Into::into).collect();
    match command.as_str() {
        "demo" => demo(songs),
        "import" if files.is_empty() => import::folder(Path::new("import"), songs),
        "import" => files.iter().try_for_each(|f| import::one(f, songs, true).with_context(|| f.display().to_string())),
        "beat" => files.iter().try_for_each(|f| beat(f)),
        "check" => check(songs),
        "dist" => dist::make(),
        "try-update" => try_update::run(),
        "sounds" => sounds::pack(),
        "private" => private::project(),
        _ => bail!("{HELP}"),
    }
}

fn beat(file: &Path) -> Result<()> {
    let onsets = djc_analysis::Onsets::new(&djc_audio::Clip::load(file)?);
    println!("{}", file.display());
    for (bpm, [beat, half, quarter]) in djc_analysis::rank(&onsets) {
        let fit = djc_analysis::find_beat(&onsets, Some(bpm));
        println!(
            "  {bpm:7.2} BPM  beat {beat:.4}  half {half:.4}  quarter {quarter:.4}  first bar {:.3} s  clarity {:.2}",
            fit.offset, fit.clarity
        );
    }
    Ok(())
}

fn demo(songs: &Path) -> Result<()> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = synth::all().into_iter().map(|t| s.spawn(move || demo_song(songs, &t))).collect();
        jobs.into_iter().try_for_each(|j| j.join().expect("render thread panicked"))
    })
}

fn demo_song(songs: &Path, t: &synth::Tune) -> Result<()> {
    let made = t.render();
    let song = package::write(
        songs,
        package::Package {
            id: t.id,
            tracks: t
                .tracks
                .iter()
                .map(|(title, artist)| Track {
                    title: (*title).into(),
                    artist: (*artist).into(),
                    source: "Made by djc-tools".into(),
                    license: "Part of this project".into(),
                })
                .collect(),
            charter: "DJ Clone",
            genre: t.genre,
            tempo: TempoMap::constant(t.bpm, 0.0),
            gain: 1.0,
            // Bar 12, the start of the third part.
            preview: 12.0 * 240.0 / t.bpm,
            stems: made.stems,
            rate: synth::voices::RATE,
            plan: &made.plan,
        },
    )?;
    println!("{}", song.file.title());
    Ok(())
}

/// Loads every song like the game does, and checks that a perfect run gets a full combo on every chart.
fn check(songs: &Path) -> Result<()> {
    let library = Library::for_game(songs);
    let mut problems = library.errors.iter().map(|e| e.to_string()).collect::<Vec<_>>();
    for song in &library.songs {
        println!("{} ({})", song.file.title(), song.id);
        for path in song.stems().into_iter().flatten().filter(|s| !s.exists()).map(|s| s.path()) {
            problems.push(format!("{}: {} is missing", song.id, path.display()));
        }
        for d in Difficulty::ALL {
            let Some(entry) = song.file.charts.get(&d) else { continue };
            let (chart, _) = match song.compiled(d) {
                Ok(c) => c,
                Err(e) => {
                    problems.push(format!("{} {d:?}: {e}", song.id));
                    continue;
                }
            };
            let chart = Arc::new(chart);
            let mut s = Session::new(chart.clone(), Rules::for_difficulty(d));
            perfect_run(&chart).into_iter().for_each(|i| s.input(i));
            s.advance(chart.end + 5.0);
            let stats = s.stats();
            println!(
                "  {d:?}: level {}, {} notes, {} crossfades, {} euphoria, best run {}",
                entry.level,
                chart.notes.len(),
                chart.fader.len(),
                chart.euphoria.len(),
                stats.score
            );
            if !stats.full_combo() {
                problems.push(format!("{} {d:?}: cannot be played perfectly ({:?})", song.id, stats));
            }
        }
    }
    if problems.is_empty() {
        println!("{} songs, no problems", library.songs.len());
        return Ok(());
    }
    bail!("{} problems:\n{}", problems.len(), problems.join("\n"))
}
