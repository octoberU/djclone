use super::*;
use crate::mix::{BAR, Clip, Mix, Part, Route, Sound};
use crate::notes::{fader_at, mistakes};
use crate::{Project, Sheet, Source};
use djc_core::{Difficulty, FaderPos, Lane, Note, NoteKind, Span, TempoMap};
use std::sync::Arc;

/// Something that sounds a bit like music: `on` says how loud a 16th is.
fn stem(first: i32, count: i32, on: impl Fn(i32) -> f32) -> Stem {
    let loud: Vec<f32> = (first..first + count).map(&on).collect();
    let hit = (first..first + count).map(|k| (on(k) - 0.5 * on(k - 1)).max(0.0)).collect();
    Stem { first, start: loud.clone(), loud, hit, level: 0.15 }
}

/// Two songs of 64 bars at 120 BPM: 16 quiet bars, 16 full ones, and again. Song A sings in the first half of every
/// bar, song B in the second.
fn ear() -> Ear {
    let full = |k: i32| if k.div_euclid(16 * 16) % 2 == 1 { 1.0 } else { 0.25 };
    let voice = |from: i32| {
        move |k: i32| {
            let x = k.rem_euclid(16) - from;
            if (0..7).contains(&x) && x % 3 != 2 { 0.7 + 0.3 * ((k / 16) % 3) as f32 / 3.0 } else { 0.0 }
        }
    };
    let song = |from: i32| {
        [
            stem(0, 1024, move |k| if k % 4 == 0 { full(k) } else { 0.3 * full(k) }),
            stem(0, 1024, move |k| if k % 8 == 0 { full(k) } else { 0.5 * full(k) }),
            stem(0, 1024, voice(from)),
            stem(0, 1024, move |k| if k % 2 == 0 { 0.9 } else { 0.4 }),
        ]
    };
    Ear([song(0), song(8)])
}

/// In stems. The drums and the bass of song A are muted, and those of song B are on the red lane.
fn project() -> Project {
    let source = |name: &str| Source {
        tempo: TempoMap::constant(120.0, 0.0),
        length: 128.0,
        ..Source::new(name, TempoMap::constant(120.0, 0.0), 128.0)
    };
    let mut p = crate::testing::project();
    p.sources = vec![source("sources/a.mp3"), source("sources/b.mp3")];
    p.mix = Some(Mix::new(&mut p.sources));
    p.split(0);
    p.split(1);
    for r in &mut p.mix.as_mut().unwrap().rows {
        if let Some(v) = r.of.filter(|v| matches!(v.part, Part::Drums | Part::Bass)) {
            (r.mute, r.lane) = (v.song == 0, Route::Red);
        }
    }
    let empty = |level| Sheet { level, chart: Arc::default() };
    p.charts = Difficulty::ALL.into_iter().map(|d| (d, empty(d as u8 + 2))).collect();
    p
}

fn board(p: &Project) -> Board {
    Board::new(p, Arc::new(ear()), 0).unwrap()
}

/// What is heard on each lane in every 16th: the song, the stem, and the tick of the song.
fn heard(mix: &Mix, from: Tick, to: Tick) -> Vec<Vec<(Route, Sound, Tick)>> {
    let mut out = vec![];
    for t in (from..to).step_by(STEP as usize) {
        let mut now: Vec<_> = mix
            .rows
            .iter()
            .filter(|r| !r.mute)
            .flat_map(|r| r.clips.iter().filter(|c| !c.mute).map(move |c| (r, c)))
            .filter(|(_, c)| (c.at..c.end()).contains(&t))
            .map(|(r, c)| (c.lane.unwrap_or(r.lane), c.sound, c.from + t - c.at))
            .collect();
        now.sort_by_key(|n| format!("{n:?}"));
        out.push(now);
    }
    out
}

#[test]
fn every_move_can_be_played_everywhere() {
    let p = project();
    let b = board(&p);
    assert_eq!(b.spots.len(), 16);
    for spot in 0..b.spots.len() {
        for what in Move::ALL {
            let mut p = p.clone();
            b.make(spot, what, [spot, 0]).place(&mut p);
            for (d, sheet) in &p.charts {
                let name = format!("{} in section {spot} on {}", what.name(), d.name());
                sheet.chart.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(mistakes(&sheet.chart), [], "{name}");
                assert!(sheet.chart.notes.len() < 22, "{name}: {} notes are too many", sheet.chart.notes.len());
                if *d == Difficulty::Easy {
                    assert!(sheet.chart.fader.is_empty() && sheet.chart.spikes.is_empty(), "{name}");
                }
            }
        }
    }
}

#[test]
fn every_note_plays_something() {
    let p = project();
    let b = board(&p);
    for spot in 0..b.spots.len() {
        for what in Move::ALL {
            let made = b.make(spot, what, [0; 2]);
            for d in Difficulty::ALL {
                for n in &made.chart(d).notes {
                    let from = (n.tick - made.span.0) / STEP;
                    let to = from + (n.kind.len() / STEP).clamp(2, 4);
                    let lane = Route::ALL[n.lane.index()];
                    let sounds = made.puts.iter().filter(|p| p.lane == lane && p.at < to && p.at + p.len > from);
                    assert!(sounds.count() > 0, "{} in section {spot}: {n:?}", what.name());
                }
            }
        }
    }
}

#[test]
fn samples_are_only_heard_with_a_red_note() {
    let mut short = project();
    let mix = short.mix.as_mut().unwrap();
    (mix.start, mix.end) = (Some(0), Some(6 * BAR + 11 * STEP));
    for p in [project(), short] {
        let b = board(&p);
        for spot in 0..b.spots.len() {
            for what in Move::ALL {
                let made = b.make(spot, what, [0; 2]);
                let (start, end) = made.span;
                for put in made.puts.iter().filter(|p| start + p.at * STEP < end) {
                    let name = format!("{} in section {spot}: {put:?}", what.name());
                    let at = start + put.at * STEP;
                    assert_eq!(put.sample, put.lane == Route::Red, "{name}");
                    if !put.sample {
                        // What is on the other lanes goes on where the song is, also under a scratch.
                        assert_eq!(put.from, at + b.spots[spot].shift[put.voice.song], "{name}");
                        continue;
                    }
                    for d in Difficulty::ALL {
                        let mut red = made.chart(d).notes.iter().filter(|n| n.lane == Lane::Red);
                        let on = red.any(|n| n.tick == at || (n.tick..n.tick + n.kind.len()).contains(&at));
                        assert!(on, "{name} has no note on {}", d.name());
                    }
                }
            }
        }
    }
}

#[test]
fn it_gets_harder_with_the_difficulty() {
    let p = project();
    let b = board(&p);
    let mut count = [0; 4];
    for spot in 0..b.spots.len() {
        for what in Move::ALL {
            let made = b.make(spot, what, [0; 2]);
            for d in Difficulty::ALL {
                let c = made.chart(d);
                count[d as usize] += c.notes.len() + c.fader.len() + c.spikes.len();
            }
        }
    }
    assert!(count.windows(2).all(|w| w[0] < w[1]), "{count:?}");
}

#[test]
fn only_its_own_section_changes() {
    let mut p = project();
    let b = board(&p);
    let mix = p.mix.as_mut().unwrap();
    mix.auto = crate::mix::alternate(BAR, 20 * BAR);
    let tap = |tick, lane| Note { tick, lane, kind: NoteKind::Tap };
    let old = Chart {
        notes: vec![
            Note { tick: 3 * BAR, lane: Lane::Red, kind: NoteKind::Hold { len: 2 * BAR } },
            tap(5 * BAR, Lane::Blue),
            tap(8 * BAR, Lane::Blue),
        ],
        fader: vec![djc_core::FaderChange { tick: 5 * BAR, pos: FaderPos::Right }],
        ..Default::default()
    };
    p.charts.get_mut(&Difficulty::Hard).unwrap().chart = Arc::new(old.clone());
    for what in Move::ALL {
        let mut after = p.clone();
        let made = b.make(1, what, [0; 2]);
        assert_eq!(made.span, (4 * BAR, 8 * BAR));
        made.place(&mut after);
        let (m0, m1) = (p.mix.as_ref().unwrap(), after.mix.as_ref().unwrap());
        for (from, to) in [(0, 4 * BAR), (8 * BAR, 60 * BAR)] {
            assert_eq!(heard(m0, from, to), heard(m1, from, to), "{}", what.name());
        }
        assert_eq!(m0.ends(), m1.ends());
        assert_eq!(crate::mix::fader_at(&m1.auto, 6 * BAR), FaderPos::Center);
        assert_eq!(crate::mix::fader_at(&m1.auto, 8 * BAR), FaderPos::Left);
        let chart = &after.charts[&Difficulty::Hard].chart;
        assert_eq!(chart.notes[0], Note { kind: NoteKind::Hold { len: BAR }, ..old.notes[0] }, "it ends in time");
        assert_eq!(chart.notes.last(), old.notes.last());
        assert_eq!(crate::notes::fader_at(chart, 8 * BAR), FaderPos::Right, "as it was");
        assert_eq!(crate::notes::fader_at(chart, 3 * BAR), FaderPos::Center);
    }
}

#[test]
fn a_move_can_be_replaced_as_if_it_had_never_been_there() {
    let p = project();
    let b = board(&p);
    for (i, &first) in Move::ALL.iter().enumerate() {
        let mut twice = p.clone();
        // All around it too, which is the hard case for finding out where the songs were.
        for spot in 4..=8 {
            b.make(spot, first, [3, 2]).place(&mut twice);
        }
        let again = board(&twice);
        assert_eq!(again.spots, b.spots, "{} hides where the songs are", first.name());
        let next = Move::ALL[(i + 5) % Move::ALL.len()];
        again.make(6, next, [0; 2]).place(&mut twice);
        let mut once = p.clone();
        for spot in [4, 5, 7, 8] {
            b.make(spot, first, [3, 2]).place(&mut once);
        }
        b.make(6, next, [0; 2]).place(&mut once);
        let (m1, m2) = (once.mix.as_ref().unwrap(), twice.mix.as_ref().unwrap());
        assert_eq!(heard(m1, 0, 40 * BAR), heard(m2, 0, 40 * BAR), "{} after {}", next.name(), first.name());
        assert_eq!(once.charts, twice.charts);
    }
}

#[test]
fn it_knows_its_own_moves_again() {
    let p = project();
    let b = board(&p);
    for what in Move::ALL {
        let mut p = p.clone();
        b.make(2, what, [1, 0]).place(&mut p);
        for (&d, sheet) in &p.charts {
            let found = b.placed(2, &sheet.chart, d, None);
            // Easy charts of different moves can be the same.
            let same = found.is_some_and(|f| b.make(2, f, [0; 2]).chart(d) == b.make(2, what, [0; 2]).chart(d));
            assert!(same, "{} on {}: {found:?}", what.name(), d.name());
            assert_eq!(b.placed(3, &sheet.chart, d, Some(what)), None);
        }
        let chart = Arc::make_mut(&mut p.charts.get_mut(&Difficulty::Expert).unwrap().chart);
        chart.notes.remove(0);
        assert_eq!(b.placed(2, chart, Difficulty::Expert, Some(what)), None, "changed by hand");
    }
}

#[test]
fn busy_parts_get_busy_moves() {
    let p = project();
    let b = board(&p);
    let energy: Vec<usize> = b.spots.iter().map(|s| s.energy).collect();
    assert_eq!(energy, [0, 0, 0, 0, 2, 2, 1, 2, 0, 0, 0, 0, 2, 2, 1, 2]);
    let quiet = b.suited(0, Difficulty::Hard, &[]);
    let peak = b.suited(4, Difficulty::Hard, &[]);
    assert_eq!(quiet.len(), Move::ALL.len());
    let place = |list: &[Move], m: Move| list.iter().position(|x| *x == m).unwrap();
    assert!(place(&quiet, Move::Ride) < 3 && place(&quiet, Move::SwapScratch) > 8);
    assert!(place(&peak, Move::SwapScratch) < 3 && place(&peak, Move::Ride) > 8);
    // The same again is offered later.
    assert!(place(&b.suited(5, Difficulty::Hard, &[peak[0]]), peak[0]) > 0);
}

#[test]
fn sections_begin_where_the_song_does() {
    let mut p = project();
    let mix = p.mix.as_mut().unwrap();
    mix.start = Some(7 * BAR);
    mix.end = Some(17 * BAR);
    let b = board(&p);
    let spots: Vec<_> = b.spots.iter().map(|s| (s.at / BAR, s.end / BAR)).collect();
    assert_eq!(spots, [(7, 11), (11, 15), (15, 17)], "the last one is short");
    for what in Move::ALL {
        let mut p = p.clone();
        b.make(2, what, [0; 2]).place(&mut p);
        let mix = p.mix.as_ref().unwrap();
        assert_eq!(mix.ends(), (7 * BAR, 17 * BAR));
        assert!(p.charts.values().flat_map(|s| &s.chart.notes).all(|n| n.tick + n.kind.len() <= 17 * BAR));
    }
    let moved = Board::new(&p, Arc::new(ear()), 1).unwrap();
    assert_eq!(moved.spots[0].at, 8 * BAR);
    // Nothing to work with.
    p.sources.truncate(1);
    assert!(Board::new(&p, Arc::new(ear()), 0).is_none());
}

#[test]
fn a_song_that_was_moved_keeps_its_place() {
    let mut p = project();
    let mix = p.mix.as_mut().unwrap();
    for r in mix.rows.iter_mut().filter(|r| r.of.is_some_and(|v| v.song == 1)) {
        r.clips.iter_mut().for_each(|c| c.at += 8 * BAR);
    }
    let b = board(&p);
    assert_eq!((b.spots[3].shift, b.spots[0].shift[0]), ([0, -8 * BAR], 0));
    // Song A is over by the end, so an earlier phrase of it is used.
    let last = b.spots.last().unwrap();
    assert!(last.at >= 64 * BAR && last.end + last.shift[0] <= 64 * BAR, "{last:?}");
    assert_eq!(last.shift[0] % (4 * BAR), 0);
}

#[test]
fn the_end_still_fades_out() {
    let mut p = project();
    let mix = p.mix.as_mut().unwrap();
    // Song B ends four bars before song A, which fades out.
    for r in mix.rows.iter_mut().filter(|r| r.of.is_some_and(|v| v.song == 1)) {
        r.clips.iter_mut().for_each(|c| c.at -= 4 * BAR);
    }
    let mut ear = ear();
    for stem in &mut ear.0[0] {
        stem.loud[60 * 16..].iter_mut().chain(&mut stem.start[60 * 16..]).for_each(|v| *v *= 0.3);
    }
    let b = Board::new(&p, Arc::new(ear.clone()), 0).unwrap();
    let last = b.spots.len() - 1;
    assert!(b.spots[last].shift[1] < 0 && b.spots[last].fade < 0.35, "{:?}", b.spots[last]);
    assert_eq!((b.spots[last - 1].fade, b.spots[last].energy), (1.0, 0));
    // What is taken from elsewhere follows it. Song A does by itself.
    let loudest = |spot| {
        let made = b.make(spot, Move::SwapScratch, [0; 2]);
        made.puts.iter().filter(|p| p.voice.song == 1).map(|p| p.gain).fold(0.0, f32::max)
    };
    assert!(loudest(last) < 0.4 * loudest(last - 1), "{} {}", loudest(last), loudest(last - 1));
    // It stays that way once something was placed there.
    for what in Move::ALL {
        let mut p = p.clone();
        b.make(last, what, [0; 2]).place(&mut p);
        assert_eq!(Board::new(&p, Arc::new(ear.clone()), 0).unwrap().spots, b.spots, "{}", what.name());
    }
}

#[test]
fn the_player_can_change_the_sample() {
    let p = project();
    let b = board(&p);
    assert!(b.works() && b.samples().iter().all(|&n| n > 2), "{:?}", b.samples());
    let sample = |taste| {
        let made = b.make(4, Move::Drop, taste);
        made.puts.iter().find(|p| p.sample).unwrap().from
    };
    assert_ne!(sample([0, 0]), sample([1, 0]));
    assert_eq!(sample([0, 0]), sample([0, 5]), "this one is from the other song");
    assert_eq!(sample([0, 0]), sample([b.samples()[0], 0]), "it goes around");
    let clip = |c: &Clip| c.len == 3 * STEP;
    let mut p = p.clone();
    b.make(4, Move::Drop, [0; 2]).place(&mut p);
    let row = p.mix.as_ref().unwrap().rows.iter().find(|r| r.of.is_none()).unwrap();
    assert!(row.clips.len() > 3 && row.clips.iter().any(clip), "samples are in the samples row");
}

#[test]
fn another_difficulty_can_be_filled_later() {
    let mut p = project();
    let b = board(&p);
    let sheet = p.charts.remove(&Difficulty::Medium).unwrap();
    let all = Move::ALL.into_iter().enumerate().collect::<Vec<_>>();
    let mut whole = p.clone();
    whole.charts.insert(Difficulty::Medium, sheet.clone());
    for (spot, m) in &all {
        b.make(*spot, *m, [0; 2]).place(&mut p);
        b.make(*spot, *m, [0; 2]).place(&mut whole);
    }
    p.charts.insert(Difficulty::Medium, sheet);
    b.fill(&mut p, &all, Difficulty::Medium);
    assert_eq!(p, whole);
}

#[test]
fn a_tape_goes_around() {
    let p = project();
    let b = board(&p);
    for (i, &what) in Move::ALL.iter().enumerate() {
        let next = Move::ALL[(i + 1) % Move::ALL.len()];
        let mut p = p.clone();
        b.make(2, what, [0; 2]).place(&mut p);
        b.make(3, next, [0; 2]).place(&mut p);
        for sheet in p.charts.values() {
            let lap = (8 * BAR, 12 * BAR);
            // Twice around, and then on to the next section in the middle of the third time.
            let t = tape(&sheet.chart, 12 * BAR, &[lap, (8 * BAR, 9 * BAR), (12 * BAR, 16 * BAR)]);
            t.validate().unwrap();
            let part = |c: &Chart, from: Tick, to: Tick| {
                let notes = c.notes.iter().filter(|n| (from..to).contains(&n.tick));
                let fader = (from..to).step_by(60).map(|t| fader_at(c, t)).collect::<Vec<_>>();
                (notes.map(|n| (n.tick - from, n.lane)).collect::<Vec<_>>(), fader)
            };
            let c = &sheet.chart;
            assert_eq!(part(&t, 0, 12 * BAR), part(c, 0, 12 * BAR));
            assert_eq!(part(&t, 12 * BAR, 16 * BAR), part(c, 8 * BAR, 12 * BAR), "{}", what.name());
            assert_eq!(part(&t, 16 * BAR, 17 * BAR), part(c, 8 * BAR, 9 * BAR));
            assert_eq!(part(&t, 17 * BAR, 21 * BAR), part(c, 12 * BAR, 16 * BAR), "{}", next.name());
            assert!(t.notes.iter().all(|n| n.tick + n.kind.len() <= 21 * BAR));
        }
    }
}

#[test]
fn a_free_mix_suggests_the_song_that_sings() {
    let p = project();
    let b = board(&p);
    // Song A sings in the first half of every bar, song B in the second. No peak here.
    let spot = b.spots.iter().position(|s| s.energy < 2).unwrap();
    let made = b.make(spot, Move::Mix, [0; 2]);
    let from = made.span.0;
    for d in [Difficulty::Medium, Difficulty::Hard, Difficulty::Expert] {
        let c = made.chart(d);
        assert_eq!(c.free_fader, [Span { tick: from + BAR, len: 2 * BAR }]);
        let at = |bar: i32, beat: i32| fader_at(c, from + bar * BAR + beat * 480);
        let bar = |bar| [0, 1, 2, 3].map(|beat| at(bar, beat));
        let turns = [FaderPos::Left, FaderPos::Left, FaderPos::Right, FaderPos::Right];
        assert_eq!((bar(1), bar(2), at(3, 0)), (turns, turns, FaderPos::Center), "{}", d.name());
        assert!(c.notes.iter().all(|n| !c.free_at(n.tick)));
    }
    let easy = made.chart(Difficulty::Easy);
    assert!(easy.free_fader.is_empty() && easy.fader.iter().all(|f| f.pos == FaderPos::Center));
    assert_eq!(easy.notes.len(), 4, "a note for every bar");
    // Both songs run through the whole zone.
    for lane in [Route::Green, Route::Blue] {
        assert!((16..48).all(|k| made.puts.iter().any(|p| p.lane == lane && (p.at..p.at + p.len).contains(&k))));
    }
    // It goes away again with the next move.
    let mut p = p.clone();
    made.place(&mut p);
    assert_eq!(b.placed(spot, &p.charts[&Difficulty::Hard].chart, Difficulty::Hard, None), Some(Move::Mix));
    b.make(spot, Move::Ride, [0; 2]).place(&mut p);
    assert!(p.charts[&Difficulty::Hard].chart.free_fader.is_empty());
}

#[test]
fn a_free_mix_without_voices_takes_turns_anyway() {
    let p = project();
    let mut ear = ear();
    for song in &mut ear.0 {
        song[2] = stem(0, 1024, |_| 0.0);
    }
    let b = Board::new(&p, Arc::new(ear), 0).unwrap();
    for spot in 0..b.spots.len() {
        let made = b.make(spot, Move::Mix, [0; 2]);
        let c = made.chart(Difficulty::Hard);
        let hints = c.fader.iter().filter(|f| c.free_at(f.tick)).count();
        assert!((5..=9).contains(&hints), "{hints} in section {spot}");
    }
}
