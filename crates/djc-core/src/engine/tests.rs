use super::*;
use crate::bot::perfect_run;
use crate::chart::{AutoFade, Chart, FaderChange, Note, Span};
use crate::effect::EffectZone;
use crate::time::{PPQ, TempoMap, Tick};

/// 120 BPM: one beat is half a second.
fn session_with(chart: Chart, rules: Rules) -> Session {
    Session::new(Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap()), rules)
}
fn session(chart: Chart) -> Session {
    session_with(chart, Rules::default())
}
fn note(beat: f64, lane: Lane, kind: NoteKind) -> Note {
    Note { tick: (beat * PPQ as f64) as Tick, lane, kind }
}
fn taps(count: usize) -> Chart {
    Chart { notes: (0..count).map(|i| note(2.0 + i as f64, Lane::Red, NoteKind::Tap)).collect(), ..Default::default() }
}
fn at(time: f64, action: Action) -> Input {
    Input { time, action }
}
fn events(s: &mut Session) -> Vec<Event> {
    s.drain_events().collect()
}

#[test]
fn tap_window_edges() {
    for (offset, hit) in [(-0.101, false), (-0.0999, true), (0.0, true), (0.0999, true), (0.101, false)] {
        let mut s = session(taps(1));
        s.input(at(1.0 + offset, Action::Down(Lane::Red)));
        assert_eq!(s.note(0).phase == Phase::Hit, hit, "offset {offset}");
        assert_eq!(
            s.score(),
            if !hit {
                0
            } else if offset == 0.0 {
                105
            } else {
                100
            }
        );
    }
}

#[test]
fn wrong_lane_and_stray_press_break_streak() {
    let mut s = session(taps(3));
    s.input(at(1.0, Action::Down(Lane::Red)));
    assert_eq!(s.streak(), 1);
    s.input(at(1.25, Action::Down(Lane::Blue)));
    assert_eq!(s.streak(), 0);
    let mut lenient = session_with(taps(3), Rules { strict_taps: false, ..Rules::default() });
    lenient.input(at(1.0, Action::Down(Lane::Red)));
    lenient.input(at(1.25, Action::Down(Lane::Blue)));
    assert_eq!(lenient.streak(), 1);
}

#[test]
fn multiplier_follows_the_streak() {
    let mut s = session(taps(40));
    for (i, input) in
        perfect_run(&s.chart.clone()).into_iter().filter(|i| matches!(i.action, Action::Down(_))).enumerate()
    {
        s.input(input);
        s.input(at(input.time + 0.02, Action::Up(Lane::Red)));
        assert_eq!(s.streak_multiplier(), (1 + (i as u32 + 1) / 8).min(4));
    }
    // Eight taps each at x1, x2 and x3, then sixteen at x4 (a tap scores before it extends the streak),
    // all perfect, plus the hot start bonus.
    assert_eq!(s.score(), 105 * (8 + 16 + 24 + 64) + 2000);
}

#[test]
fn misses_mute_the_lane_until_the_next_hit() {
    let mut s = session(taps(2));
    s.advance(1.2);
    assert!(!s.lane_audible(Lane::Red));
    s.input(at(1.5, Action::Down(Lane::Red)));
    assert!(s.lane_audible(Lane::Red));
}

#[test]
fn a_cut_lane_comes_back_after_a_second_without_another_miss() {
    let mut s = session(Chart {
        notes: vec![
            note(2.0, Lane::Red, NoteKind::Tap),
            note(3.0, Lane::Red, NoteKind::Tap),
            note(9.0, Lane::Red, NoteKind::Tap),
        ],
        ..Default::default()
    });
    // Missed at 1.1 and again at 1.6 s.
    s.advance(1.2);
    assert_eq!(s.lane_state(Lane::Red), LaneState::Cut);
    s.advance(2.5);
    assert!(!s.lane_audible(Lane::Red), "the second miss starts the second anew");
    s.advance(2.65);
    assert!(s.lane_audible(Lane::Red));
    assert_eq!((s.lane_state(Lane::Red), s.streak()), (LaneState::Playing, 0));
}

#[test]
fn the_game_makes_automatic_crossfades_alone() {
    use FaderPos::*;
    let auto = |beat: f64, len: f64, pos| AutoFade {
        span: Span { tick: (beat * PPQ as f64) as Tick, len: (len * PPQ as f64) as Tick },
        pos,
    };
    let chart = Chart {
        notes: vec![note(5.0, Lane::Blue, NoteKind::Tap), note(12.0, Lane::Red, NoteKind::Tap)],
        fader: vec![FaderChange { tick: 2 * PPQ, pos: Left }, FaderChange { tick: 10 * PPQ, pos: Center }],
        auto_fader: vec![auto(4.0, 2.0, Right), auto(6.0, 1.0, Center)],
        ..Default::default()
    };
    let heard = |s: &Session| [Lane::Green, Lane::Blue].map(|l| s.lane_audible(l));
    let mut s = session(chart.clone());
    s.input(at(1.0, Action::Fader(Left)));
    s.advance(1.9);
    assert_eq!(heard(&s), [true, false]);
    s.advance(2.1);
    assert_eq!((heard(&s), s.mix()), ([false, true], Left), "heard, but the player stays on the left");
    s.input(at(2.5, Action::Down(Lane::Blue)));
    assert_eq!(s.note(0).phase, Phase::Hit, "although the player's crossfader is on the other side");
    s.advance(3.1);
    assert_eq!(heard(&s), [true, true]);
    s.advance(3.6);
    assert_eq!((heard(&s), s.streak(), s.stats().fades_total), ([true, false], 2, 2));

    // Whoever follows what is heard is not punished, if they come back.
    let mut s = session(chart.clone());
    s.input(at(1.0, Action::Fader(Left)));
    s.input(at(2.0, Action::Fader(Right)));
    s.advance(3.6);
    assert!(!s.mix_lost());
    s.advance(4.0);
    assert!(s.mix_lost());

    let mut s = session(chart);
    perfect_run(&s.chart.clone()).into_iter().for_each(|i| s.input(i));
    s.advance(20.0);
    assert!(s.stats().full_combo());
}

/// On the left, then from side to side every eighth of a beat, ending on the right.
fn zigzag() -> Chart {
    let f = |tick, pos| FaderChange { tick, pos };
    let side = |i: Tick| if i % 2 == 0 { FaderPos::Right } else { FaderPos::Left };
    Chart {
        notes: vec![note(1.0, Lane::Red, NoteKind::Tap), note(8.0, Lane::Red, NoteKind::Tap)],
        fader: vec![f(PPQ, FaderPos::Left), f(4 * PPQ, FaderPos::Center), f(9 * PPQ / 2, FaderPos::Right)],
        spikes: (0..4).map(|i| crate::Spike { tick: 4 * PPQ + i * PPQ / 8, pos: side(i), len: PPQ / 8 }).collect(),
        ..Default::default()
    }
}

#[test]
fn spikes_from_side_to_side_count_one_by_one_and_are_heard_as_written() {
    use FaderPos::*;
    let play = |late: [f64; 4], back: f64| {
        let mut s = session(zigzag());
        s.input(at(0.5, Action::Down(Lane::Red)));
        s.input(at(0.51, Action::Fader(Left)));
        for (i, late) in late.into_iter().enumerate() {
            s.input(at(2.0 + 0.0625 * i as f64 + late, Action::Fader(if i % 2 == 0 { Right } else { Left })));
        }
        s.input(at(2.25 + back, Action::Fader(Right)));
        s
    };
    // The step to the middle is not judged: a tap, two crossfades and four spikes.
    let mut s = play([0.05, -0.02, 0.04, 0.0], 0.02);
    s.advance(3.0);
    assert_eq!((missed(&s), s.streak(), s.stats().fades_total), (0, 7, 6));
    // Whatever the hand does in between, the lanes change on the beat.
    let mut s = session(zigzag());
    s.input(at(0.5, Action::Fader(Left)));
    s.advance(1.9);
    let cuts = s.cuts().unwrap();
    let heard = [1.99, 2.01, 2.06, 2.07, 2.12, 2.13, 2.18, 2.19, 2.24].map(|t| cuts.at(t));
    assert_eq!(heard, [Left, Right, Right, Left, Left, Right, Right, Left, Left]);
    assert_eq!(cuts.at(2.1), Left);
    // Nobody at the crossfader is not heard as if somebody was.
    s.advance(2.4);
    assert!(missed(&s) > 0 && s.cuts().is_none());
    assert!(s.lane_audible(Lane::Green) || !s.lane_kept(Lane::Green));
}

#[test]
fn a_spike_lasts_as_long_as_it_says_however_long_the_hand_takes() {
    let mut chart = spikes();
    chart.spikes[0].len = PPQ / 4;
    let mut s = session(chart);
    s.input(at(0.5, Action::Down(Lane::Red)));
    s.input(at(0.95, Action::Fader(FaderPos::Right)));
    s.advance(0.99);
    assert!(s.lane_audible(Lane::Green), "early is not heard");
    s.advance(1.12);
    assert!(!s.lane_audible(Lane::Green));
    s.advance(1.13);
    assert!(s.lane_audible(Lane::Green), "late back is not heard");
    s.input(at(1.14, Action::Fader(FaderPos::Center)));
    s.advance(1.15);
    let cuts = s.cuts().unwrap();
    assert_eq!((cuts.at(1.2), cuts.at(1.26)), (FaderPos::Center, FaderPos::Right));
}

#[test]
fn crossfades_are_heard_on_the_beat_unless_the_hand_is_wrong() {
    use FaderPos::*;
    let f = |beat, pos| FaderChange { tick: beat * PPQ, pos };
    // To the left at 2 s, and through the middle to the right at 4 s.
    let chart = || Chart {
        notes: vec![note(1.0, Lane::Red, NoteKind::Tap), note(12.0, Lane::Red, NoteKind::Tap)],
        fader: vec![f(4, Left), f(8, Right)],
        ..Default::default()
    };
    // When blue goes out and comes back, by what the mixer is told every 10 ms, 20 ms ahead of what is judged.
    let heard = |moves: &[(f64, FaderPos)]| {
        let mut s = session(chart());
        let (mut moves, mut out) = (moves.iter().peekable(), vec![]);
        let mut before = true;
        for k in 0..600 {
            let t = k as f64 * 0.01;
            while let Some(&(time, pos)) = moves.next_if(|m| m.0 <= t) {
                s.input(at(time, Action::Fader(pos)));
            }
            s.advance(t);
            let plan = s.cuts();
            for ms in 0..10 {
                let t = t + 0.02 + ms as f64 * 0.001;
                let now = s.lane_kept(Lane::Blue)
                    && plan.map_or_else(|| s.lane_audible(Lane::Blue), |p| p.at(t).lane_audible(Lane::Blue));
                if now != std::mem::replace(&mut before, now) {
                    out.push((t * 1000.0).round() as i32);
                }
            }
        }
        out
    };
    let close = |heard: Vec<i32>, wanted: &[i32]| {
        let near = heard.len() == wanted.len() && heard.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 1);
        assert!(near, "{heard:?} instead of {wanted:?}");
    };
    close(heard(&[(1.93, Left), (3.92, Center), (3.95, Right)]), &[2000, 4000]);
    close(heard(&[(2.08, Left), (4.05, Center), (4.09, Right)]), &[2000, 4000]);
    // Far too early is heard at once, and only once.
    close(heard(&[(1.5, Left), (4.0, Right)]), &[1520, 4000]);
    // Whoever does not come at all hears it until it is too late, and nothing of the next one.
    let missed = heard(&[]);
    assert!(missed.len() == 2 && missed[0] == 2000 && (2150..2200).contains(&missed[1]), "{missed:?}");
}

/// Three quick crossfades to the right, an eighth of a beat apart, and one from the left to the middle.
fn spikes() -> Chart {
    let f = |beat: f64, pos| FaderChange { tick: (beat * PPQ as f64) as Tick, pos };
    Chart {
        notes: vec![note(1.0, Lane::Red, NoteKind::Tap), note(12.0, Lane::Red, NoteKind::Tap)],
        fader: vec![f(6.0, FaderPos::Left)],
        spikes: [f(2.0, FaderPos::Right), f(2.5, FaderPos::Right), f(3.0, FaderPos::Right), f(8.0, FaderPos::Center)]
            .map(crate::Spike::from)
            .to_vec(),
        ..Default::default()
    }
}

fn missed(s: &Session) -> usize {
    (0..s.chart.spikes.len()).filter(|&i| s.spike(i) == Phase::Missed).count()
}

#[test]
fn spikes_need_a_flick_each() {
    use FaderPos::*;
    let mut s = session(spikes());
    s.input(at(0.5, Action::Down(Lane::Red)));
    for t in [0.95, 1.3, 1.52] {
        s.input(at(t, Action::Fader(Right)));
        s.input(at(t + 0.06, Action::Fader(Center)));
    }
    s.advance(2.0);
    assert_eq!((missed(&s), s.streak(), s.mix_lost()), (0, 4, false));
    s.input(at(3.0, Action::Fader(Left)));
    // Straight through the middle to the other side still counts.
    s.input(at(4.05, Action::Fader(Right)));
    s.input(at(4.15, Action::Fader(Left)));
    s.advance(5.5);
    assert_eq!((missed(&s), s.streak()), (0, 6));

    // Staying across is one flick, not three.
    let mut s = session(spikes());
    s.input(at(1.0, Action::Fader(Right)));
    s.advance(2.5);
    assert_eq!(missed(&s), 2);
    assert!(s.mix_lost());

    // Not moving at all.
    let mut s = session(spikes());
    s.advance(2.0);
    assert_eq!((missed(&s), s.mix_lost()), (3, false));
}

#[test]
fn euphoria_plays_the_spikes() {
    let mut chart = spikes();
    chart.euphoria = vec![Span { tick: 0, len: PPQ * 3 / 2 }];
    let mut s = session(chart);
    s.input(at(0.5, Action::Down(Lane::Red)));
    s.input(at(0.6, Action::Euphoria));
    s.advance(1.05);
    assert!(!s.lane_audible(Lane::Green), "the lane drops out for a moment");
    s.advance(1.2);
    assert!(s.lane_audible(Lane::Green));
    s.advance(4.5);
    assert_eq!((missed(&s), s.streak()), (0, 6));
}

#[test]
fn a_slow_scratch_needs_the_platter_to_keep_going_the_right_way() {
    let chart = || Chart {
        notes: vec![note(2.0, Lane::Blue, NoteKind::SlowScratch { len: 2 * PPQ, dir: ScratchDir::Up })],
        ..Default::default()
    };
    let play = |way: i32, until: f64| {
        let mut s = session(chart());
        s.input(at(1.0, Action::Down(Lane::Blue)));
        let mut t = 1.01;
        while t < until {
            s.input(at(t, Action::Motion(way)));
            t += 0.016;
        }
        s.advance(3.0);
        (s.note(0).phase, s.note(0).steps.iter().filter(|&&d| d).count())
    };
    assert_eq!(play(1, 2.0), (Phase::Hit, 8));
    assert_eq!(play(-1, 2.0), (Phase::Missed, 0));
    // One push at the start is not enough.
    assert_eq!(play(1, 1.1).0, Phase::Missed);
    let mut any = chart();
    any.notes[0].kind = NoteKind::SlowScratch { len: PPQ, dir: ScratchDir::Any };
    assert!(any.check().is_err());
}

#[test]
fn hold_scores_the_same_at_any_frame_rate() {
    let chart = Chart { notes: vec![note(2.0, Lane::Green, NoteKind::Hold { len: 4 * PPQ })], ..Default::default() };
    let run = |dt: f64, release: f64| {
        let mut s = session(chart.clone());
        s.input(at(1.0, Action::Down(Lane::Green)));
        let mut t = 1.0;
        while t < release {
            t += dt;
            s.advance(t.min(release));
        }
        s.input(at(release, Action::Up(Lane::Green)));
        s.advance(4.0);
        s.score()
    };
    let full = run(1.0 / 60.0, 3.0);
    assert!((full as i32 - 265).abs() <= 1, "{full}");
    assert!((run(1.0 / 1000.0, 3.0) as i32 - full as i32).abs() <= 1);
    assert!((run(1.0 / 60.0, 2.0) as i32 - 185).abs() <= 1);
}

#[test]
fn a_tap_can_start_when_a_scratch_ends() {
    let scratch = NoteKind::Scratch { len: PPQ / 4, step: PPQ / 4, dir: ScratchDir::Up };
    let notes = vec![note(1.0, Lane::Blue, scratch), note(1.25, Lane::Blue, NoteKind::Tap)];
    let mut s = session(Chart { notes, ..Chart::default() });
    for i in perfect_run(&s.chart) {
        s.input(i);
    }
    s.advance(2.0);
    assert!(s.stats().full_combo());
}

#[test]
fn scratch_needs_button_motion_and_direction() {
    let chart = |dir| Chart {
        notes: vec![note(2.0, Lane::Blue, NoteKind::Scratch { len: 2 * PPQ, step: PPQ / 2, dir })],
        ..Default::default()
    };
    let run = |dir, held: bool, sign: i32| {
        let mut s = session(chart(dir));
        if held {
            s.input(at(0.9, Action::Down(Lane::Blue)));
        }
        for i in 0..4 {
            s.input(at(1.02 + i as f64 * 0.25, Action::Motion(sign)));
        }
        s.advance(2.5);
        s.note(0).phase
    };
    assert_eq!(run(ScratchDir::Any, true, 1), Phase::Hit);
    assert_eq!(run(ScratchDir::Any, false, 1), Phase::Missed);
    assert_eq!(run(ScratchDir::Up, true, 1), Phase::Hit);
    assert_eq!(run(ScratchDir::Up, true, -1), Phase::Missed);
}

#[test]
fn one_flick_cannot_clear_a_whole_scratch() {
    let chart = Chart {
        notes: vec![note(2.0, Lane::Blue, NoteKind::Scratch { len: 2 * PPQ, step: PPQ / 2, dir: ScratchDir::Any })],
        ..Default::default()
    };
    let mut s = session(chart);
    s.input(at(0.95, Action::Down(Lane::Blue)));
    for i in 0..20 {
        s.input(at(1.0 + i as f64 * 0.002, Action::Motion(5)));
    }
    s.advance(2.5);
    assert_eq!(s.note(0).phase, Phase::Missed);
}

/// Arrows up and down in turn, an eighth of a second apart from 1 s on.
fn arrows(count: i32) -> Session {
    let len = PPQ / 4;
    let notes = (0..count)
        .map(|i| {
            let dir = if i % 2 == 0 { ScratchDir::Up } else { ScratchDir::Down };
            Note { tick: 2 * PPQ + i * len, lane: Lane::Blue, kind: NoteKind::Scratch { len, step: len, dir } }
        })
        .collect();
    let mut s = session(Chart { notes, ..Default::default() });
    s.input(at(0.9, Action::Down(Lane::Blue)));
    s
}
/// Turns the platter for a while, as a slow hand does: every other reading is a rest.
fn turn(s: &mut Session, from: f64, to: f64, way: i32) {
    let mut t = from;
    while t < to {
        s.input(at(t, Action::Motion(way)));
        s.input(at(t + 0.005, Action::Motion(0)));
        t += 0.01;
    }
}

#[test]
fn an_arrow_wants_the_record_to_turn_as_it_crosses_the_line() {
    let hit = |from: f64, to: f64| {
        let mut s = arrows(1);
        turn(&mut s, 1.0 + from, 1.0 + to, 1);
        s.note(0).steps[0]
    };
    assert!(hit(-0.10, 0.02), "still on its way");
    assert!(hit(-0.06, -0.01), "a quick flick");
    assert!(hit(0.04, 0.10));
    assert!(!hit(-0.09, -0.03), "over too soon");
    assert!(!hit(0.055, 0.12), "too late");
}

#[test]
fn rubbing_out_of_time_does_not_clear_arrows() {
    // As fast as the arrows, but half a stroke off: each one is over before its arrow, and the next goes the other way.
    let mut s = arrows(8);
    for i in 0..9 {
        let from = 0.93 + i as f64 * 0.125 - 0.125;
        turn(&mut s, from, from + 0.04, if i % 2 == 0 { -1 } else { 1 });
    }
    s.advance(3.0);
    assert!((0..8).all(|i| s.note(i).phase == Phase::Missed));
}

#[test]
fn one_stroke_is_one_arrow_however_long_it_is() {
    let len = PPQ / 4;
    let kind = NoteKind::Scratch { len, step: len, dir: ScratchDir::Up };
    let notes = (0..3).map(|i| Note { tick: 2 * PPQ + i * len, lane: Lane::Blue, kind }).collect();
    let mut s = session(Chart { notes, ..Default::default() });
    s.input(at(0.9, Action::Down(Lane::Blue)));
    turn(&mut s, 1.0, 1.4, 1);
    assert_eq!([0, 1, 2].map(|i| s.note(i).steps[0]), [true, false, false]);
}

#[test]
fn a_lane_is_only_played_with_the_crossfader_on_it() {
    use FaderPos::*;
    // Green and blue on every beat, on the left from 2 s and in the middle again from 4 s.
    let fader = vec![FaderChange { tick: 4 * PPQ, pos: Left }, FaderChange { tick: 8 * PPQ, pos: Center }];
    let notes: Vec<_> = (2..12).map(|b| note(b as f64, Lane::Green, NoteKind::Tap)).collect();
    let hits = |pos: FaderPos, moved: f64, beat: f64| {
        let mut s = session(Chart { notes: notes.clone(), fader: fader.clone(), ..Default::default() });
        s.input(at(0.9, Action::Down(Lane::Red)));
        s.input(at(moved, Action::Fader(pos)));
        s.input(at(beat * 0.5, Action::Down(Lane::Green)));
        s.note(beat as usize - 2).phase == Phase::Hit
    };
    // At once, long before the mix is lost.
    assert!(!hits(Right, 1.45, 3.0) && !hits(Left, 1.45, 3.0));
    assert!(hits(Center, 1.45, 3.0));
    // Around a crossfade there is time to make it.
    assert!(hits(Left, 1.98, 4.0) && hits(Center, 1.98, 4.0) && !hits(Right, 1.98, 4.0));
    assert!(hits(Left, 2.0, 5.0) && !hits(Center, 2.0, 5.0));
}

#[test]
fn a_tap_on_a_lane_that_is_cut_breaks_the_streak() {
    let notes = vec![note(2.0, Lane::Red, NoteKind::Tap), note(3.0, Lane::Green, NoteKind::Tap)];
    let mut s = session(Chart { notes, ..Default::default() });
    s.input(at(1.0, Action::Down(Lane::Red)));
    s.input(at(1.48, Action::Fader(FaderPos::Right)));
    assert_eq!(s.streak(), 1);
    s.input(at(1.5, Action::Down(Lane::Green)));
    assert_eq!((s.note(1).phase, s.streak()), (Phase::Pending, 0));
    assert!(events(&mut s).contains(&Event::Stray { lane: Lane::Green }));
}

#[test]
fn a_press_with_nothing_there_breaks_the_streak_on_every_difficulty() {
    for d in crate::Difficulty::ALL {
        let mut s = session_with(taps(3), Rules::for_difficulty(d));
        s.input(at(1.0, Action::Down(Lane::Red)));
        s.input(at(1.25, Action::Down(Lane::Blue)));
        assert_eq!(s.streak(), 0, "{d:?}");
    }
}

#[test]
fn a_song_ends_on_a_beat() {
    let out = |notes: Vec<Note>, fades: &[(f64, FaderPos)]| {
        let fader = fades.iter().map(|&(b, pos)| FaderChange { tick: (b * PPQ as f64) as Tick, pos }).collect();
        session(Chart { notes, fader, ..Default::default() }).chart.out() * 2.0
    };
    let tap = |beat| note(beat, Lane::Red, NoteKind::Tap);
    assert_eq!(out(vec![tap(64.0)], &[]), 64.0);
    assert_eq!(out(vec![tap(63.5)], &[(62.0, FaderPos::Center)]), 64.0);
    assert_eq!(out(vec![tap(60.0)], &[(66.0, FaderPos::Center)]), 66.0);
    // The last stroke starts on the beat, a long note ends on it.
    let len = PPQ / 4;
    assert_eq!(out(vec![note(64.0, Lane::Blue, NoteKind::Scratch { len, step: len, dir: ScratchDir::Up })], &[]), 64.0);
    assert_eq!(out(vec![note(60.0, Lane::Blue, NoteKind::Hold { len: 4 * PPQ })], &[]), 64.0);
    // A bridge stops in between.
    assert!((out(vec![tap(60.0)], &[(62.773, FaderPos::Center)]) - 62.773).abs() < 0.002);
}

#[test]
fn presses_are_expected_where_there_is_something_to_hit() {
    let mut s = session(Chart {
        notes: vec![note(2.0, Lane::Red, NoteKind::Tap), note(4.0, Lane::Blue, NoteKind::FreeScratch { len: PPQ })],
        ..Default::default()
    });
    assert!(s.expects(Lane::Red, 0.95) && !s.expects(Lane::Red, 0.85) && !s.expects(Lane::Green, 1.0));
    assert!(s.expects(Lane::Blue, 1.6) && s.expects(Lane::Blue, 2.4) && !s.expects(Lane::Blue, 2.5));
    s.input(at(1.0, Action::Down(Lane::Red)));
    assert!(!s.expects(Lane::Red, 1.0), "it is hit already");
}

fn fades() -> Chart {
    let f = |beat: Tick, pos| FaderChange { tick: beat * PPQ, pos };
    Chart { fader: vec![f(4, FaderPos::Left), f(6, FaderPos::Center)], ..taps(1) }
}

#[test]
fn fades_hit_early_on_time_and_late_but_not_missed() {
    for (time, phase) in
        [(1.0, Phase::Hit), (1.9, Phase::Hit), (2.0, Phase::Hit), (2.14, Phase::Hit), (2.2, Phase::Missed)]
    {
        let mut s = session(fades());
        s.input(at(time, Action::Fader(FaderPos::Left)));
        s.advance(2.4);
        assert_eq!(s.fade(0), phase, "moved at {time}");
    }
}

#[test]
fn fades_can_be_recovered_after_a_miss() {
    let mut s = session(fades());
    s.input(at(2.5, Action::Fader(FaderPos::Left)));
    assert_eq!(s.fade(0), Phase::Missed);
    s.input(at(3.0, Action::Fader(FaderPos::Center)));
    assert_eq!(s.fade(1), Phase::Hit);
}

#[test]
fn quick_fades_have_non_overlapping_windows() {
    let f = |tick, pos| FaderChange { tick, pos };
    let chart = Chart { fader: vec![f(1920, FaderPos::Left), f(1980, FaderPos::Center)], ..taps(1) };
    let s = session(chart);
    assert!(s.fade_window(0).1 <= s.fade_window(1).0 + 1e-9);
}

#[test]
fn euphoria_is_earned_spent_and_doubles_score() {
    let mut chart = taps(8);
    chart.euphoria = vec![Span { tick: 2 * PPQ, len: 2 * PPQ }];
    let mut s = session(chart.clone());
    s.input(at(1.0, Action::Down(Lane::Red)));
    assert_eq!(s.bars(), 0);
    s.input(at(1.5, Action::Down(Lane::Red)));
    assert_eq!(s.bars(), 1);
    s.input(at(1.6, Action::Euphoria));
    assert!(s.euphoria_active());
    let before = s.score();
    s.input(at(2.0, Action::Down(Lane::Red)));
    assert_eq!(s.score() - before, 210);
    s.advance(20.0);
    assert!(!s.euphoria_active());

    let mut missed = session(chart);
    missed.advance(1.3);
    missed.input(at(1.5, Action::Down(Lane::Red)));
    assert_eq!(missed.bars(), 0);
    assert!(events(&mut missed).contains(&Event::PhraseBroken { index: 0 }));
}

#[test]
fn rewind_rearms_notes_and_doubles_the_replay() {
    let mut s = session_with(taps(20), Rules { rewind_streak: 10, ..Rules::default() });
    for i in 0..10 {
        s.input(at(1.0 + i as f64 * 0.5, Action::Down(Lane::Red)));
    }
    assert_eq!(s.rewinds(), 1);
    s.input(at(5.7, Action::Rewind));
    assert!((s.time() - 1.7).abs() < 1e-9);
    assert_eq!(s.note(1).phase, Phase::Hit);
    assert_eq!(s.note(2).phase, Phase::Pending);
    let (before, mult) = (s.score(), s.streak_multiplier());
    s.input(at(2.0, Action::Down(Lane::Red)));
    assert_eq!(s.score() - before, 105 * mult * 2);
    s.input(at(2.1, Action::Rewind));
    assert_eq!(s.rewinds(), 0);
}

fn everything() -> Chart {
    let mut notes: Vec<_> = (0..64).map(|i| note(2.0 + i as f64 * 0.5, Lane::ALL[i % 3], NoteKind::Tap)).collect();
    notes.push(note(40.0, Lane::Green, NoteKind::Hold { len: 2 * PPQ }));
    notes.push(note(40.0, Lane::Blue, NoteKind::Scratch { len: 2 * PPQ, step: PPQ / 4, dir: ScratchDir::Any }));
    notes.push(note(42.0, Lane::Green, NoteKind::Scratch { len: PPQ, step: PPQ / 2, dir: ScratchDir::Down }));
    notes.push(note(44.0, Lane::Red, NoteKind::FreeScratch { len: 4 * PPQ }));
    notes.push(note(50.0, Lane::Blue, NoteKind::SlowScratch { len: 3 * PPQ, dir: ScratchDir::Down }));
    let fader = (0..8)
        .map(|i| FaderChange {
            tick: (3 + i * 4) * PPQ,
            pos: [FaderPos::Left, FaderPos::Center, FaderPos::Right, FaderPos::Center][i as usize % 4],
        })
        .collect();
    let spikes = (0..6).map(|i| crate::Spike { tick: 36 * PPQ + i * PPQ / 4, pos: FaderPos::Right, len: 0 }).collect();
    let mut c =
        Chart { notes, fader, spikes, euphoria: vec![Span { tick: 4 * PPQ, len: 8 * PPQ }], ..Default::default() };
    c.normalize();
    c
}

#[test]
fn bot_gets_a_full_combo_and_five_stars() {
    let mut s = session(everything());
    for i in perfect_run(&s.chart.clone()) {
        s.input(i);
    }
    s.advance(60.0);
    let stats = s.stats();
    assert!(stats.full_combo(), "{stats:?}");
    assert_eq!(stats.stars, 5);
    assert_eq!(stats.score, Session::perfect_score(&s.chart, &s.rules));
    assert!(s.finished());
    assert_eq!(events(&mut s).iter().filter(|e| matches!(e, Event::Finished)).count(), 1);
}

#[test]
fn everything_can_be_played_again_after_a_rewind() {
    let chart = Arc::new(everything().compile(&TempoMap::constant(120.0, 0.0)).unwrap());
    let run = perfect_run(&chart);
    for step in 1..(chart.end * 8.0) as usize {
        let turn = step as f64 / 8.0;
        let mut s = Session::new(chart.clone(), Rules { rewind_streak: 1, ..Rules::default() });
        run.iter().filter(|i| i.time <= turn).for_each(|&i| s.input(i));
        s.input(at(turn, Action::Rewind));
        let Some(Event::Rewound { to, .. }) = events(&mut s).into_iter().find(|e| matches!(e, Event::Rewound { .. }))
        else {
            continue;
        };
        // The hands go back to where they were at that time.
        for lane in Lane::ALL {
            s.input(at(to, Action::Up(lane)));
        }
        let then = |i: &&Input| i.time < to && !matches!(i.action, Action::Motion(_));
        let fader = run.iter().filter(then).rfind(|i| matches!(i.action, Action::Fader(_)));
        s.input(at(to, fader.map_or(Action::Fader(FaderPos::Center), |i| i.action)));
        for lane in Lane::ALL {
            let held = |i: &&Input| i.action == Action::Down(lane) || i.action == Action::Up(lane);
            if run.iter().filter(then).rfind(held).is_some_and(|i| i.action == Action::Down(lane)) {
                s.input(at(to, Action::Down(lane)));
            }
        }
        run.iter().filter(|i| i.time >= to).for_each(|&i| s.input(i));
        s.advance(chart.end + 1.0);
        let missed: Vec<_> = events(&mut s)
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::NoteMissed { .. }
                        | Event::FadeMissed { .. }
                        | Event::SpikeMissed { .. }
                        | Event::Stray { .. }
                )
            })
            .collect();
        assert!(missed.is_empty(), "from {turn} to {to}: {missed:?}");
    }
}

#[test]
fn doing_nothing_scores_nothing() {
    let mut s = session(everything());
    s.advance(60.0);
    assert_eq!(s.score(), 0);
    let hits = s.stats();
    assert_eq!(hits.notes_hit, 0);
    assert_eq!((hits.fades_hit, hits.fades_total), (0, 14));
}

#[test]
fn a_run_can_join_part_way() {
    let mut chart = taps(6);
    chart.notes[4].kind = NoteKind::Hold { len: PPQ / 2 };
    chart.fader =
        vec![FaderChange { tick: 0, pos: FaderPos::Left }, FaderChange { tick: 5 * PPQ, pos: FaderPos::Center }];
    chart.euphoria = vec![Span { tick: 2 * PPQ, len: 2 * PPQ }, Span { tick: 4 * PPQ, len: 3 * PPQ }];
    let chart = Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
    let from = chart.notes[3].start;
    let mut s = Session::joining(chart.clone(), Rules::default(), from, 1000);
    assert_eq!((s.time(), s.score(), s.fader()), (from, 0, FaderPos::Left), "the fade at the join is still to come");
    assert_eq!((s.note(2).phase, s.note(3).phase), (Phase::Hit, Phase::Pending));
    assert!(!s.phrase_alive(0) && s.phrase_alive(1), "a phrase that is over gives nothing");
    for i in perfect_run(&chart).into_iter().filter(|i| i.time >= from) {
        s.input(i);
    }
    s.advance(chart.end + 1.0);
    assert!(s.finished() && s.stats().full_combo());
    assert_eq!(s.streak(), 4, "three notes and a fade");
    assert_eq!(s.bars(), 1);
}

#[test]
fn a_wrong_crossfader_ends_the_streak_until_it_is_put_right() {
    let fader = vec![FaderChange { tick: 4 * PPQ, pos: FaderPos::Left }];
    // Red is never cut by the crossfader, so only the streak shows a lost mix.
    let notes =
        (2..12).map(|b| note(b as f64, if b % 2 == 0 { Lane::Red } else { Lane::Green }, NoteKind::Tap)).collect();
    let mut s = session(Chart { notes, fader, ..Default::default() });
    let play = |s: &mut Session, beats: std::ops::Range<i32>| {
        for b in beats {
            let lane = if b % 2 == 0 { Lane::Red } else { Lane::Green };
            s.input(at(b as f64 * 0.5, Action::Down(lane)));
            s.input(at(b as f64 * 0.5 + 0.05, Action::Up(lane)));
        }
    };
    play(&mut s, 2..5);
    assert_eq!((s.streak(), s.mix_lost()), (3, false), "there is time to move it");
    play(&mut s, 5..8);
    assert_eq!((s.streak(), s.mix_lost()), (0, true));
    assert_eq!(s.note(3).phase, Phase::Missed, "green is further out than the crossfader");
    s.input(at(3.8, Action::Fader(FaderPos::Left)));
    assert!(!s.mix_lost());
    play(&mut s, 8..10);
    assert_eq!(s.streak(), 2);
    // The same without a crossfade in the chart. Now green is silent.
    s.input(at(4.6, Action::Fader(FaderPos::Right)));
    s.advance(4.7);
    assert_eq!(s.streak(), 2);
    play(&mut s, 10..12);
    s.advance(6.0);
    assert_eq!((s.note(8).phase, s.note(9).phase, s.streak()), (Phase::Hit, Phase::Missed, 0));
    let e = events(&mut s);
    assert_eq!(e.iter().filter(|e| **e == Event::MixLost).count(), 2);
    assert_eq!(e.iter().filter(|e| **e == Event::MixFound).count(), 1);
}

#[test]
fn moving_the_crossfader_a_little_early_is_fine() {
    let mut s = session(Chart { fader: vec![FaderChange { tick: 4 * PPQ, pos: FaderPos::Left }], ..taps(4) });
    s.input(at(1.0, Action::Down(Lane::Red)));
    s.input(at(1.88, Action::Fader(FaderPos::Left)));
    s.advance(2.4);
    assert!(!events(&mut s).contains(&Event::MixLost));
}

/// A two-beat scratch in eighths: strokes are due at 1.0, 1.25, 1.5 and 1.75.
fn scratching(strokes: &[f64]) -> Session {
    let kind = NoteKind::Scratch { len: 2 * PPQ, step: PPQ / 2, dir: ScratchDir::Any };
    let mut s = session(Chart { notes: vec![note(2.0, Lane::Blue, kind)], ..Default::default() });
    s.input(at(0.95, Action::Down(Lane::Blue)));
    for (i, &t) in strokes.iter().enumerate() {
        // The platter reports every 4 ms while it moves.
        for k in 0..20 {
            s.input(at(t + k as f64 * 0.004, Action::Motion(if i % 2 == 0 { 3 } else { -3 })));
        }
        s.input(at(t + 0.08, Action::Motion(0)));
    }
    s
}

#[test]
fn bidirectional_steps_report_the_motion_that_earned_them() {
    let mut s = scratching(&[1.0, 1.25, 1.5, 1.75]);
    let directions: Vec<_> = events(&mut s)
        .into_iter()
        .filter_map(|e| match e {
            Event::ScratchStep { dir, .. } => Some(dir),
            _ => None,
        })
        .collect();
    use ScratchDir::{Down, Up};
    assert_eq!(directions, [Up, Down, Up, Down]);
    assert_eq!(s.platter_direction(), None);
    s.input(at(1.85, Action::Motion(-3)));
    assert_eq!(s.platter_direction(), Some(Down));
    s.advance(1.95);
    assert_eq!(s.platter_direction(), None);
}

#[test]
fn scratch_strokes_may_be_early_or_late() {
    for shift in [-0.05, -0.02, 0.0, 0.06, 0.09] {
        let mut s = scratching(&[1.0 + shift, 1.25 + shift, 1.5 + shift, 1.75 + shift]);
        assert_eq!(s.note(0).steps, [true; 4], "shifted by {shift}");
        s.advance(2.5);
        assert_eq!(s.note(0).phase, Phase::Hit);
    }
    assert_eq!(scratching(&[1.0]).note(0).steps, [true, false, false, false]);
}

#[test]
fn one_push_does_not_clear_the_next_up_arrow_in_a_fast_run() {
    let len = PPQ / 8;
    let notes = (0..3)
        .map(|i| {
            let dir = if i == 1 { ScratchDir::Down } else { ScratchDir::Up };
            Note { tick: 2 * PPQ + i * len, lane: Lane::Blue, kind: NoteKind::Scratch { len, step: len, dir } }
        })
        .collect();
    let mut s = session(Chart { notes, ..Default::default() });
    s.input(at(1.0, Action::Down(Lane::Blue)));
    // 62.5 ms apart.
    for time in [1.03, 1.034, 1.038] {
        s.input(at(time, Action::Motion(3)));
        assert!(s.note(0).steps[0]);
        assert!(!s.note(2).steps[0]);
    }
    s.input(at(1.07, Action::Motion(-3)));
    s.input(at(1.12, Action::Motion(3)));
    assert!(s.note(1).steps[0] && s.note(2).steps[0]);
}

#[test]
fn a_new_arrow_takes_priority_over_the_previous_scratch_tail() {
    let sequence = NoteKind::Scratch { len: 8 * PPQ, step: PPQ / 2, dir: ScratchDir::Any };
    let up = NoteKind::Scratch { len: PPQ / 4, step: PPQ / 4, dir: ScratchDir::Up };
    let notes = vec![note(0.0, Lane::Green, sequence), note(8.0, Lane::Green, up)];
    let chart = Chart { notes, ..Default::default() };
    let mut s = session(chart.clone());
    s.input(at(4.0, Action::Down(Lane::Green)));
    s.input(at(4.02, Action::Motion(3)));
    assert!(!s.note(0).steps[15]);
    assert!(s.note(1).steps[0]);

    let mut s = session(chart);
    for input in perfect_run(&s.chart) {
        s.input(input);
    }
    assert!(s.note(0).steps.iter().all(|&hit| hit));
    assert!(s.note(1).steps[0]);
}

#[test]
fn a_scratch_is_in_play_while_its_button_is_down() {
    let mut s = scratching(&[1.0]);
    assert_eq!(s.note(0).phase, Phase::Active);
    s.input(at(1.2, Action::Up(Lane::Blue)));
    s.advance(1.21);
    assert_eq!(s.note(0).phase, Phase::Pending);
    s.input(at(1.3, Action::Down(Lane::Blue)));
    s.input(at(1.31, Action::Motion(3)));
    assert_eq!((s.note(0).phase, s.note(0).steps[1]), (Phase::Active, true));
    assert!(!events(&mut s).iter().any(|e| matches!(e, Event::Stray { .. })));
}

#[test]
fn a_free_scratch_can_be_joined_late_and_let_go_of() {
    let mut s = session(Chart {
        notes: vec![note(2.0, Lane::Green, NoteKind::FreeScratch { len: 4 * PPQ })],
        ..Default::default()
    });
    s.input(at(1.6, Action::Down(Lane::Green)));
    s.advance(1.7);
    assert_eq!((s.note(0).phase, s.streak()), (Phase::Active, 1));
    s.input(at(2.0, Action::Up(Lane::Green)));
    let paused = s.score();
    s.advance(2.4);
    assert_eq!(s.score(), paused);
    s.input(at(2.5, Action::Down(Lane::Green)));
    s.advance(3.5);
    assert!(s.score() > paused && s.note(0).phase == Phase::Hit && s.streak() == 1);
}

#[test]
fn lanes_play_from_the_first_hit_until_a_miss() {
    let mut s = session(taps(3));
    assert_eq!(s.lane_state(Lane::Red), LaneState::Waiting);
    s.input(at(1.0, Action::Down(Lane::Red)));
    assert_eq!(s.lane_state(Lane::Red), LaneState::Playing);
    s.advance(1.7);
    assert_eq!(s.lane_state(Lane::Red), LaneState::Cut);
    assert_eq!(s.lane_state(Lane::Blue), LaneState::Waiting);
}

/// Taps on every beat, with an effect zone from beat 4 to 8 (2 s to 4 s).
fn zone() -> Session {
    session(Chart {
        effects: vec![EffectZone { span: Span { tick: 4 * PPQ, len: 4 * PPQ }, ..Default::default() }],
        ..taps(9)
    })
}

/// Turns the dial back and forth.
fn wiggle(s: &mut Session, from: f64, to: f64) {
    let steps = ((to - from) * 100.0).round() as i32;
    (0..steps).for_each(|k| s.input(at(from + k as f64 * 0.01, Action::Dial(0.2 * (k as f32 * 0.1).sin()))));
}

#[test]
fn turning_the_dial_in_a_zone_doubles_points_while_it_turns() {
    let mut s = zone();
    wiggle(&mut s, 0.5, 1.5);
    assert!(s.effect().is_none() && !s.effect_turned(), "outside a zone it does nothing");
    s.advance(2.1);
    assert_eq!(
        (s.effect(), s.multiplier()),
        (Some((0, 0.0)), s.streak_multiplier()),
        "it starts clean, wherever the dial is"
    );
    let before = s.score();
    wiggle(&mut s, 2.2, 3.0);
    assert!(s.score() > before, "turning earns points of its own");
    assert!(s.effect().unwrap().1.abs() > 0.1);
    assert_eq!(s.multiplier(), 2 * s.streak_multiplier());
    s.advance(3.6);
    assert_eq!(s.multiplier(), s.streak_multiplier(), "it stopped turning");
    s.advance(4.1);
    assert!(s.effect().is_none());
    let turned =
        |e: &Event| matches!(e, Event::EffectStarted { .. } | Event::EffectTurned { .. } | Event::EffectEnded { .. });
    let e: Vec<_> = events(&mut s).into_iter().filter(turned).collect();
    assert_eq!(
        e,
        [Event::EffectStarted { index: 0 }, Event::EffectTurned { index: 0 }, Event::EffectEnded { index: 0 }]
    );
}

#[test]
fn a_trembling_dial_is_not_turning_and_a_full_turn_has_no_seam() {
    let mut s = zone();
    s.advance(2.1);
    for k in 0..100 {
        s.input(at(2.1 + k as f64 * 0.01, Action::Dial(if k % 30 == 0 { 0.501 } else { 0.5 })));
    }
    assert!(!s.effect_turned());
    // 0.98 to -0.98 is a small step across the wrap.
    s.input(at(3.2, Action::Dial(0.98)));
    let before = s.effect().unwrap().1;
    s.input(at(3.3, Action::Dial(-0.98)));
    assert!(s.effect_turned() && s.effect().unwrap().1 >= before);
}

#[test]
fn a_scratch_pays_for_the_press_and_for_every_stroke() {
    let mut s = scratching(&[1.0, 1.25, 1.5, 1.75]);
    assert_eq!((s.score(), s.streak()), (100 + 4 * 25, 1), "strokes do not count for the streak");
    s.advance(2.5);
    assert_eq!((s.note(0).phase, s.streak()), (Phase::Hit, 1));
    let hits = events(&mut s).iter().filter(|e| matches!(e, Event::NoteHit { .. })).count();
    assert_eq!(hits, 1, "it is reported when the button goes down");
}

#[test]
fn the_crossfader_earns_points_on_its_side() {
    let f = |beat: Tick, pos| FaderChange { tick: beat * PPQ, pos };
    let run = |stay: bool| {
        // A last tap keeps the chart going.
        let notes = vec![note(20.0, Lane::Red, NoteKind::Tap)];
        let mut s =
            session(Chart { notes, fader: vec![f(4, FaderPos::Left), f(8, FaderPos::Center)], ..Default::default() });
        s.input(at(2.0, Action::Fader(FaderPos::Left)));
        if !stay {
            s.input(at(3.0, Action::Fader(FaderPos::Center)));
        }
        s.input(at(4.0, Action::Fader(FaderPos::Center)));
        s.advance(5.0);
        s.score()
    };
    // Two crossfades and four beats, or two beats.
    assert!((run(true) as i32 - 360).abs() <= 1, "{}", run(true));
    assert!((run(false) as i32 - 280).abs() <= 1, "{}", run(false));
}

#[test]
fn a_hot_start_needs_every_note_from_the_first() {
    let run = |skip: Option<usize>| {
        let mut s = session(taps(40));
        for i in (0..40).filter(|&i| Some(i) != skip) {
            s.input(at(1.0 + i as f64 * 0.5, Action::Down(Lane::Red)));
        }
        events(&mut s).iter().filter(|e| matches!(e, Event::HotStart { points: 2000 })).count()
    };
    assert_eq!([run(None), run(Some(0)), run(Some(14)), run(Some(20))], [1, 0, 0, 1]);
}

#[test]
fn a_crossfade_brings_its_lane_back_and_counts_for_the_streak() {
    let f = |beat: Tick, pos| FaderChange { tick: beat * PPQ, pos };
    // Green and blue are both missed at 1 s, then the fader goes left at 2 s, to the middle at 3 s and right at 4 s.
    let notes = vec![
        note(2.0, Lane::Green, NoteKind::Tap),
        note(2.0, Lane::Blue, NoteKind::Tap),
        note(20.0, Lane::Red, NoteKind::Tap),
    ];
    let chart = Chart {
        notes,
        fader: vec![f(4, FaderPos::Left), f(6, FaderPos::Center), f(8, FaderPos::Right)],
        ..Default::default()
    };
    let states = |s: &Session| Lane::ALL.map(|l| s.lane_state(l));
    use LaneState::*;
    let mut s = session(chart.clone());
    s.advance(1.5);
    assert_eq!(states(&s), [Cut, Waiting, Cut]);
    s.input(at(2.0, Action::Fader(FaderPos::Left)));
    assert_eq!((states(&s), s.streak()), ([Playing, Waiting, Cut], 1), "blue is not in the mix");
    s.input(at(3.0, Action::Fader(FaderPos::Center)));
    assert_eq!((states(&s), s.streak()), ([Playing, Waiting, Playing], 2));

    // After a missed crossfade the next one counts again.
    let mut s = session(chart);
    s.advance(2.5);
    assert!(s.mix_lost());
    s.input(at(2.95, Action::Fader(FaderPos::Right)));
    s.input(at(4.0, Action::Fader(FaderPos::Center)));
    s.input(at(4.05, Action::Fader(FaderPos::Right)));
    assert_eq!((s.fade(2), s.mix_lost(), s.streak()), (Phase::Hit, false, 1));
    assert_eq!(s.lane_state(Lane::Blue), Playing);
}

#[test]
fn a_rewind_takes_back_perfect_hits() {
    let mut s = session_with(taps(20), Rules { rewind_streak: 10, ..Rules::default() });
    for i in 0..10 {
        s.input(at(1.0 + i as f64 * 0.5, Action::Down(Lane::Red)));
    }
    assert_eq!(s.stats().perfects, 10);
    s.input(at(5.7, Action::Rewind));
    assert_eq!(s.stats().perfects, 2);
}

#[test]
fn charts_and_tempos_that_would_hang_the_game_are_refused() {
    let scratch = |step| Chart {
        notes: vec![Note {
            tick: 0,
            lane: Lane::Blue,
            kind: NoteKind::Scratch { len: 9_000_000, step, dir: ScratchDir::Any },
        }],
        ..Default::default()
    };
    assert!(scratch(1).check().is_err());
    assert!(scratch(PPQ).check().is_err());
    assert!(scratch(1_000_000).check().is_ok());
    assert!(TempoMap::constant(120.0, 1e9).validate().is_err());
    assert!(TempoMap::constant(120.0, -30.0).validate().is_ok());
}

#[test]
fn a_freestyle_pays_for_every_tap_and_may_be_left_out() {
    // From 1 s to 3 s, with a tap right after it at 3 s and one at 4 s.
    let zone = note(2.0, Lane::Red, NoteKind::Freestyle { len: 4 * PPQ });
    let chart = Chart {
        notes: vec![zone, note(6.0, Lane::Red, NoteKind::Tap), note(8.0, Lane::Red, NoteKind::Tap)],
        euphoria: vec![Span { tick: 0, len: 10 * PPQ }],
        ..Default::default()
    };
    let press = |s: &mut Session, t: f64| {
        s.input(at(t, Action::Down(Lane::Red)));
        s.input(at(t + 0.02, Action::Up(Lane::Red)));
    };
    let mut s = session(chart.clone());
    // One a little early, and many as fast as possible.
    let taps: Vec<f64> = [0.95].into_iter().chain((0..20).map(|i| 1.2 + i as f64 * 0.07)).collect();
    taps.iter().for_each(|&t| press(&mut s, t));
    assert_eq!((s.score(), s.streak()), (21 * 10, 0));
    let heard = events(&mut s);
    assert_eq!(heard.iter().filter(|e| matches!(e, Event::Freestyle { index: 0, points: 10, .. })).count(), 21);
    assert_eq!(s.note(0).phase, Phase::Active);
    // The note beside it counts for more, and one tap too many does not hurt.
    press(&mut s, 2.95);
    assert_eq!((s.note(1).phase, s.streak()), (Phase::Hit, 1));
    press(&mut s, 3.2);
    press(&mut s, 4.0);
    s.advance(6.0);
    let stats = s.stats();
    assert!(stats.full_combo() && stats.notes_total == 2 && s.streak() == 2 && s.finished());

    // Nobody has to tap, also for the phrase and the stars.
    let mut s = session(chart.clone());
    [3.0, 4.0].into_iter().for_each(|t| press(&mut s, t));
    s.advance(6.0);
    assert!(s.stats().full_combo() && s.bars() == 1 && s.stats().stars == 5);
    assert!(!events(&mut s).iter().any(|e| matches!(e, Event::NoteMissed { .. } | Event::StreakLost { .. })));

    // Started in the middle of it, and tapped by the bot to the end.
    let compiled = Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
    let mut s = Session::joining(compiled.clone(), Rules::default(), 2.0, u32::MAX);
    perfect_run(&compiled).into_iter().filter(|i| i.time > 2.0).for_each(|i| s.input(i));
    s.advance(6.0);
    let taps = events(&mut s).iter().filter(|e| matches!(e, Event::Freestyle { .. })).count();
    assert!((2..=4).contains(&taps) && s.stats().full_combo(), "{taps}");
}

/// Two cuts from 1 s to 3 s that are only suggestions, one at its end, and a tap at 1.5 s and 4 s.
fn free_mix() -> Chart {
    let f = |beat: i32, pos| FaderChange { tick: beat * PPQ, pos };
    Chart {
        notes: vec![note(3.0, Lane::Red, NoteKind::Tap), note(8.0, Lane::Red, NoteKind::Tap)],
        fader: vec![f(3, FaderPos::Right), f(4, FaderPos::Left), f(6, FaderPos::Center)],
        spikes: vec![crate::Spike { tick: 5 * PPQ, pos: FaderPos::Right, len: 0 }],
        free_fader: vec![Span { tick: 2 * PPQ, len: 4 * PPQ }],
        euphoria: vec![Span { tick: 0, len: 10 * PPQ }],
        ..Default::default()
    }
}

fn tap_both(s: &mut Session, from: f64) {
    for t in [1.5, 4.0].into_iter().filter(|&t| t > from) {
        s.input(at(t, Action::Down(Lane::Red)));
        s.input(at(t + 0.02, Action::Up(Lane::Red)));
    }
}

#[test]
fn a_free_crossfader_pays_for_cuts_at_its_end() {
    let mut s = session(free_mix());
    let sides = [FaderPos::Left, FaderPos::Center, FaderPos::Right];
    // Over and back every eighth for a second. The way through the middle is no cut of its own.
    for k in 0..4 {
        let t = 1.6 + k as f64 * 0.25;
        for (i, pos) in [1, if k % 2 == 0 { 0 } else { 2 }].into_iter().enumerate() {
            s.input(at(t + i as f64 * 0.03, Action::Fader(sides[pos])));
        }
        assert_eq!(s.score(), 0, "nothing until the end, and no points for the side");
        assert!(s.lane_audible(Lane::Green) != s.lane_audible(Lane::Blue));
    }
    // As fast as possible only counts once in a sixteenth.
    (0..25).for_each(|i| s.input(at(2.5 + i as f64 * 0.01, Action::Fader(sides[i % 3]))));
    let heard = events(&mut s);
    let cuts = heard.iter().filter(|e| matches!(e, Event::FreeFade { index: 0, points: 150, .. })).count();
    assert_eq!(cuts, 4 + 3, "{heard:?}");
    assert!(!heard.iter().any(|e| matches!(e, Event::MixLost | Event::FadeHit { .. } | Event::FadeMissed { .. })));
    // Back in the middle a moment too late for a fade, which is fine once the zone is over.
    s.input(at(2.9, Action::Fader(FaderPos::Right)));
    s.advance(3.0);
    assert!(events(&mut s).contains(&Event::Mixed { index: 0, points: 8 * 150 }));
    assert_eq!(s.score(), 8 * 150);
}

#[test]
fn a_free_crossfader_may_be_left_alone() {
    let mut s = session(free_mix());
    tap_both(&mut s, 0.0);
    s.advance(6.0);
    let stats = s.stats();
    assert_eq!((stats.fades_total, stats.fades_hit), (1, 1), "only the one at the end is judged");
    assert!(stats.full_combo() && stats.stars == 5 && s.bars() == 1 && s.finished(), "{stats:?}");
    // Whoever forgets to come back loses the mix, but not at once.
    let mut chart = free_mix();
    chart.fader.pop();
    let mut s = session(chart);
    s.advance(3.25);
    assert!(!s.mix_lost(), "it should be on the left since 2 s");
    s.advance(3.4);
    assert!(s.mix_lost());
}

#[test]
fn the_bot_plays_what_a_free_crossfader_suggests() {
    let chart = Arc::new(free_mix().compile(&TempoMap::constant(120.0, 0.0)).unwrap());
    let run = |from: f64| {
        let mut s = Session::joining(chart.clone(), Rules::default(), from, u32::MAX);
        perfect_run(&chart).into_iter().filter(|i| i.time >= from).for_each(|i| s.input(i));
        s.advance(6.0);
        assert!(s.stats().full_combo());
        let cuts = events(&mut s).into_iter().filter(|e| matches!(e, Event::FreeFade { .. })).count();
        (cuts, s.score())
    };
    // Right, left, and over and back for the spike.
    assert_eq!(run(0.0).0, 4);
    assert_eq!(run(1.7).0, 3, "started in the middle of it");
    assert_eq!(run(3.1).0, 0);
}

#[test]
fn a_free_crossfader_stays_free_in_euphoria_and_after_a_rewind() {
    let mut s = session(free_mix());
    s.bars = 1;
    s.rewinds = 1;
    s.input(at(0.5, Action::Euphoria));
    s.input(at(2.2, Action::Fader(FaderPos::Right)));
    assert!(s.euphoria_active() && s.mix() == FaderPos::Right, "the chart suggests left");
    s.advance(3.1);
    assert_eq!((s.mix(), s.score()), (FaderPos::Center, 2 * 150 + 2 * 100), "automatic again, with a fade at the end");
    s.input(at(3.2, Action::Rewind));
    assert_eq!(s.time(), 0.0);
    s.input(at(1.2, Action::Fader(FaderPos::Center)));
    let before = s.score();
    s.advance(3.0);
    assert_eq!(s.score() - before, 4 * 150 + 4 * 100, "paid again, and twice as much");
}
