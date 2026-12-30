//! Lists the campaigns of the discs in a folder with what they unlock, and checks all charts that battles use.
//! `cargo run --release -p djc-song --example campaigns -- FOLDER`
use djc_core::{Difficulty, battle};
use djc_song::Library;

fn main() -> anyhow::Result<()> {
    let folder = std::env::args_os().nth(1).ok_or_else(|| anyhow::anyhow!("which folder?"))?;
    let mut library = Library::default();
    library.discs(folder.as_ref())?;
    for e in &library.errors {
        println!("ERROR {e:?}");
    }
    for c in &library.campaigns {
        println!(
            "\n{}: {} sets, {} mixes",
            c.name(),
            c.sets().count(),
            c.sets().map(|s| s.1.mixes.len()).sum::<usize>()
        );
        for (club, set, needs) in c.sets() {
            println!("{needs:4} {:14} {:32} {:?} {:?}", club.name, set.name, set.kind, set.opponent);
            for id in &set.mixes {
                let song = library.songs.iter().find(|s| s.id == *id).expect("known");
                if !set.kind.battle() {
                    continue;
                }
                for d in Difficulty::ALL {
                    let chart = song.chart(d)?;
                    let tempo = &song.file.tempo;
                    let (sides, marks) = battle::prepare([&chart, &chart], tempo).map_err(anyhow::Error::msg)?;
                    let recordings: Vec<_> = [0.0, 0.5, 1.0].iter().filter_map(|&l| song.recording(d, l)).collect();
                    let shares = recordings.iter().map(|r| {
                        let mine = &sides[1].notes;
                        let hit = mine
                            .iter()
                            .filter(|n| r.presses.iter().any(|p| p.lane == n.lane && (p.time - n.start).abs() < 0.12));
                        format!("{}%->{}%", r.percent, hit.count() * 100 / mine.len().max(1))
                    });
                    println!(
                        "     {:10} {d:?}: turns {:2} checkpoints {:2} notes {:4}/{:4} recordings {:?}",
                        song.id,
                        chart.turns.len(),
                        marks.len(),
                        sides[0].notes.len(),
                        sides[1].notes.len(),
                        shares.collect::<Vec<_>>()
                    );
                }
            }
        }
        println!();
        for d in &c.decks {
            println!("{:?} for {}", d.power, d.set);
        }
    }
    let split = library.songs.iter().filter(|s| s.is_battle_mix()).count();
    println!("\n{} songs, {split} battle mixes", library.songs.len());
    Ok(())
}
