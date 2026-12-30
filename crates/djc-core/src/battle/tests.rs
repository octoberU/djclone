use super::*;
use crate::chart::{FaderChange, Note, Span, Turn};
use crate::time::{PPQ, Tick};

/// 120 BPM: a beat is half a second.
fn tempo() -> TempoMap {
    TempoMap::constant(120.0, 0.0)
}

fn tap(beat: i32, lane: Lane) -> Note {
    Note { tick: beat * PPQ, lane, kind: NoteKind::Tap }
}

fn taps(count: i32) -> Chart {
    Chart { notes: (0..count).map(|i| tap(i + 4, Lane::ALL[i as usize % 3])).collect(), ..Default::default() }
}

fn battle(mode: Mode, chart: &Chart) -> Battle {
    let (charts, marks) = prepare([chart, chart], &tempo()).unwrap();
    Battle::new(mode, charts, [Difficulty::Easy; 2], [None; 2], marks)
}

/// Plays a perfect run for the players in `who`, except in the spans they skip, up to a time.
fn play(b: &mut Battle, from: f64, to: f64, skip: [&[(f64, f64)]; 2]) {
    let mut all: Vec<(usize, Input)> = vec![];
    for (who, skip) in skip.into_iter().enumerate() {
        let run = bot::run(&b.sides[who].chart, |task| {
            let Task::Note(n) = task else { return Some(0.0) };
            (!skip.iter().any(|s| (s.0..s.1).contains(&n.start))).then_some(0.0)
        });
        all.extend(run.into_iter().filter(|i| (from..to).contains(&i.time)).map(|i| (who, i)));
    }
    all.sort_by(|a, b| a.1.time.total_cmp(&b.1.time));
    for (who, i) in all {
        b.advance(i.time);
        b.input(who, i);
    }
    b.advance(to);
}

fn clashes(b: &mut Battle) -> Vec<Clash> {
    b.drain_clashes().collect()
}

#[test]
fn turns_split_a_mix_between_the_players() {
    let bar = PPQ * 4;
    let mut c = Chart {
        notes: (0..32).map(|i| tap(i, Lane::ALL[i as usize % 3])).collect(),
        fader: vec![
            FaderChange { tick: bar + PPQ, pos: FaderPos::Left },
            FaderChange { tick: 5 * bar, pos: FaderPos::Center },
        ],
        euphoria: vec![Span { tick: 4 * bar, len: bar }, Span { tick: 0, len: bar }],
        ..Default::default()
    };
    c.normalize();
    let turn = |b: Tick, green, red, blue, checkpoint| Turn { tick: b * bar, lanes: [green, red, blue], checkpoint };
    let (one, two, both) = ([true, false], [false, true], [true; 2]);
    c.turns = vec![
        turn(0, one, one, one, false),
        turn(2, two, two, two, false),
        turn(4, both, both, both, true),
        turn(6, one, two, one, false),
    ];
    let [a, b] = [0, 1].map(|who| c.side(who));
    let at = |c: &Chart, bar: i32| c.notes.iter().filter(|n| n.tick / (PPQ * 4) == bar).count();
    assert_eq!([0, 2, 4, 6].map(|i| (at(&a, i), at(&b, i))), [(4, 0), (0, 4), (4, 4), (3, 1)]);
    assert_eq!((a.euphoria.len(), b.euphoria.len()), (2, 1));
    a.check().unwrap();
    let [a, b] = [a, b].map(|c| c.compile(&tempo()).unwrap());
    // The first crossfade is in the first player's turn, and does not matter to the second one.
    assert_eq!((a.fader[0].free, b.fader[0].free, b.fader[1].free), (false, true, false));
    assert!(b.fader_rests(1.0) && !b.fader_rests(9.0) && b.resting(Lane::Green, 13.0));
    assert!(!b.resting(Lane::Red, 13.0) && b.fader_rests(1000.0));
    // Waiting for a turn costs nothing.
    let mut s = Session::new(Arc::new(b.clone()), Rules::default());
    bot::perfect_run(&b).into_iter().filter(|i| !matches!(i.action, Action::Fader(_))).for_each(|i| {
        s.input(i);
    });
    s.advance(7.9);
    assert!(!s.mix_lost() && s.streak() == 8, "{:?}", s.stats());
    assert_eq!(c.checkpoints(), [4 * bar, 31 * PPQ + 1]);
}

#[test]
fn a_checkpoint_goes_to_whoever_hits_more_and_a_majority_ends_the_battle() {
    // 8 checkpoints of 8 bars, 16 s each.
    let c = taps(8 * 32);
    let mut b = battle(Mode::Checkpoint, &c);
    assert_eq!((b.marks().len(), b.needed()), (8, 5));
    // The second player misses something in every part except the second one.
    let misses: Vec<_> = (0..8).filter(|i| *i != 1).map(|i| (16.0 * i as f64 + 5.0, 16.0 * i as f64 + 6.0)).collect();
    play(&mut b, 0.0, 33.0, [&[], &misses]);
    assert_eq!(b.results(), [Some(0), None]);
    // One draw makes the tower lower.
    assert_eq!((b.needed(), b.wins(0), b.wins(1)), (4, 1, 0));
    assert_eq!(b.height(0), 0.25);
    clashes(&mut b);
    play(&mut b, 33.0, 130.0, [&[], &misses]);
    assert_eq!((b.winner(), b.knockout(), b.wins(0)), (Some(Some(0)), true, 4));
    let end = clashes(&mut b);
    assert!(end.ends_with(&[
        Clash::Checkpoint { index: 4, winner: Some(0) },
        Clash::Knockout { who: 0 },
        Clash::Over { winner: Some(0) }
    ]));
}

#[test]
fn a_dj_battle_is_played_to_its_end_and_only_stars_have_a_rewind() {
    let c = taps(8 * 32);
    let misses: Vec<_> = (0..8).map(|i| (16.0 * i as f64 + 5.0, 16.0 * i as f64 + 6.0)).collect();
    let mut b = battle(Mode::DjBattle, &c);
    play(&mut b, 0.0, 131.0, [&[], &misses]);
    assert_eq!((b.winner(), b.knockout(), b.wins(0)), (Some(Some(0)), false, 8));
    let rewind = |c: &Clash| matches!(c, Clash::RewindReady { .. } | Clash::Knockout { .. });
    assert!(!clashes(&mut b).iter().any(rewind));
    assert_eq!((b.rewind(), b.rewind_progress(0)), (None, 0.0));
}

#[test]
fn charts_of_two_difficulties_share_their_checkpoints() {
    let (long, short) = (taps(8 * 32), taps(3 * 32));
    let count = |a, b| prepare([a, b], &tempo()).unwrap().1.len();
    assert_eq!((count(&long, &long), count(&long, &short), count(&short, &long)), (8, 3, 3));
}

#[test]
fn timing_and_stray_presses_break_a_tie() {
    let c = taps(64);
    let mut b = battle(Mode::Checkpoint, &c);
    let charts = b.sides[0].chart.clone();
    for n in &charts.notes {
        for (who, late) in [(0, 0.0), (1, if n.start < 8.0 { 0.05 } else { 0.0 })] {
            b.input(who, Input { time: n.start + late, action: Action::Down(n.lane) });
            b.input(who, Input { time: n.start + late + 0.01, action: Action::Up(n.lane) });
        }
    }
    b.advance(17.0);
    assert_eq!(b.results(), [Some(0)]);
    b.advance(200.0);
    assert_eq!(b.winner(), Some(Some(0)));
}

#[test]
fn the_rewind_is_shared_can_be_stolen_and_locks_the_other_player_out() {
    let mut c = taps(200);
    c.notes.iter_mut().for_each(|n| n.tick /= 2);
    c.normalize();
    // Four notes a second from 1 s on, and 30 in a row are needed.
    let mut b = battle(Mode::Stars, &c);
    play(&mut b, 0.0, 9.0, [&[], &[(2.0, 4.0)]]);
    assert_eq!((b.rewind(), b.rewind_progress(0)), (Some(0), 1.0));
    assert_eq!(clashes(&mut b), [Clash::RewindReady { who: 0 }]);
    // The second player starts over at that moment and takes it after 30 more.
    assert!(b.rewind_progress(1) < 0.2);
    b.input(1, Input { time: 9.0, action: Action::Rewind });
    assert_eq!((b.rewind(), b.sides[1].time()), (Some(0), 9.0), "not theirs to use");
    play(&mut b, 9.0, 16.5, [&[(10.0, 11.0)], &[]]);
    assert_eq!((b.rewind(), clashes(&mut b)), (Some(1), vec![Clash::RewindStolen { who: 1 }]));
    assert_eq!([0, 1].map(|i| b.sides[i].rewinds()), [0, 1]);

    let score = b.sides[0].score();
    b.input(1, Input { time: 16.5, action: Action::Rewind });
    assert_eq!(b.sides[1].time(), 12.5, "eight beats back");
    assert!(b.is_locked(0) && b.rewind().is_none());
    assert_eq!(clashes(&mut b), [Clash::RewindUsed { who: 1 }]);
    b.input(0, Input { time: 13.0, action: Action::Down(Lane::Green) });
    play(&mut b, 12.5, 16.4, [&[], &[]]);
    assert_eq!((b.sides[0].score(), b.sides[0].time()), (score, 16.5), "locked out");
    assert_eq!(b.sides[1].multiplier(), 8);
    play(&mut b, 16.4, 18.0, [&[], &[]]);
    assert!(!b.is_locked(0) && b.sides[0].score() > score);
    assert_eq!(clashes(&mut b)[0], Clash::LockoutOver { who: 0 });
    assert_eq!(b.rewinds_used(1), 1);
}

#[test]
fn a_freestyle_belongs_to_whoever_starts_it() {
    let mut c = taps(40);
    c.notes.push(Note { tick: 60 * PPQ, lane: Lane::Red, kind: NoteKind::Freestyle { len: 4 * PPQ } });
    c.notes.push(Note { tick: 70 * PPQ, lane: Lane::Green, kind: NoteKind::FreeScratch { len: 4 * PPQ } });
    c.notes.push(tap(80, Lane::Green));
    c.free_fader.push(Span { tick: 50 * PPQ, len: 4 * PPQ });
    let mut b = battle(Mode::Stars, &c);
    play(&mut b, 0.0, 24.0, [&[], &[]]);
    let score = b.sides[0].score();
    b.input(1, Input { time: 25.2, action: Action::Fader(FaderPos::Left) });
    b.input(0, Input { time: 25.4, action: Action::Fader(FaderPos::Left) });
    b.advance(27.5);
    assert_eq!(b.sides[0].score(), score);
    assert!(b.sides[1].score() > score);
    (0..2).for_each(|w| b.input(w, Input { time: 27.6, action: Action::Fader(FaderPos::Center) }));
    b.input(0, Input { time: 30.2, action: Action::Down(Lane::Red) });
    b.input(1, Input { time: 30.4, action: Action::Down(Lane::Red) });
    assert!(b.sides[1].is_taken(Freestyle::Sampler, 40) && !b.sides[0].is_taken(Freestyle::Sampler, 40));
    b.input(0, Input { time: 35.0, action: Action::Down(Lane::Green) });
    let streak = b.sides[1].streak();
    b.advance(39.5);
    let taken: Vec<_> = clashes(&mut b).into_iter().filter(|c| matches!(c, Clash::Taken { .. })).collect();
    assert_eq!(
        taken,
        [(1, Freestyle::Fader), (0, Freestyle::Sampler), (0, Freestyle::Scratch)]
            .map(|(who, what)| Clash::Taken { who, what })
    );
    // Losing the scratch is no miss.
    assert_eq!((b.sides[1].streak(), b.sides[1].tally(34.0, 36.0).total), (streak, 0));
}

#[test]
fn streaks_count_only_when_they_are_banked() {
    let c = taps(80);
    let bank = |t| Input { time: t, action: Action::Euphoria };
    let mut b = battle(Mode::Streak, &c);
    play(&mut b, 0.0, 12.0, [&[], &[]]);
    b.input(0, bank(12.0));
    assert_eq!((b.banked(0), b.banks(0), b.sides[0].streak()), (20, 2, 0));
    // A shorter one would not count, so it does not cost a bank.
    play(&mut b, 12.0, 15.0, [&[], &[]]);
    b.input(0, bank(15.0));
    assert_eq!((b.banked(0), b.banks(0), b.sides[0].streak()), (20, 2, 6));
    // The second player goes for more, loses it, and is banked by the end of the mix.
    play(&mut b, 15.0, 43.0, [&[], &[(30.0, 31.0)]]);
    assert_eq!((b.banked(0), b.banked(1)), (60, 22));
    assert_eq!(b.winner(), Some(Some(0)));

    let mut b = battle(Mode::Accumulator, &c);
    for t in 0..5 {
        play(&mut b, t as f64 * 6.0, (t + 1) as f64 * 6.0, [&[], &[]]);
        b.input(1, bank((t + 1) as f64 * 6.0));
    }
    assert!(clashes(&mut b).contains(&Clash::OutOfBanks { who: 1 }));
    assert_eq!((b.banks(1), b.banked(1)), (0, 8 + 12 + 12));
}

#[test]
fn a_rival_is_as_good_as_it_should_be_and_uses_its_rewind() {
    let mut c = taps(600);
    c.notes.iter_mut().for_each(|n| n.tick /= 2);
    c.normalize();
    for percent in [60.0, 80.0, 95.0f32] {
        let mut sum = 0.0;
        for seed in 0..6 {
            let mut b = battle(Mode::Stars, &c);
            let mut rival = Rival::new(1, &b.sides[1].chart.clone(), percent, None, seed);
            let mut t = 0.0;
            while b.winner().is_none() {
                t += 0.01;
                if rival.play(&mut b, t) {
                    t = b.sides[1].time();
                }
                b.advance(t);
            }
            sum += b.sides[1].stats().percent();
            assert_eq!(b.winner(), Some(Some(1)));
            assert!(percent < 90.0 || b.rewinds_used(1) > 0);
        }
        // A rewind repairs some of the misses.
        assert!((percent - 5.0..percent + 5.0).contains(&(sum / 6.0)), "{percent}: {}", sum / 6.0);
    }
    // A recording says exactly which notes were hit.
    let (charts, _) = prepare([&c, &c], &tempo()).unwrap();
    let presses: Vec<_> =
        charts[1].notes.iter().step_by(2).map(|n| Press { time: n.start + 0.01, lane: n.lane }).collect();
    let rival = Rival::new(1, &charts[1], 0.0, Some(&presses), 1);
    assert_eq!(rival.ahead().filter(|i| matches!(i.action, Action::Down(_))).count(), 300);
}

#[test]
fn a_deck_only_helps_in_the_mode_for_them() {
    let chart = taps(80);
    let score = |mode| {
        let (charts, marks) = prepare([&chart, &chart], &tempo()).unwrap();
        let powers = [Some(Power::Hyperdeck), None];
        let mut b = Battle::new(mode, charts, [Difficulty::Easy; 2], powers, marks);
        play(&mut b, 0.0, 60.0, [&[], &[]]);
        (b.sides.each_ref().map(Session::score), b.winner())
    };
    let ([a, b], winner) = score(Mode::PowerDecks);
    assert!(a > b, "{a} {b}");
    // Both have all stars, so points decide.
    assert_eq!(winner, Some(Some(0)));
    let ([a, b], winner) = score(Mode::Stars);
    assert_eq!((a, winner), (b, Some(None)));
}
