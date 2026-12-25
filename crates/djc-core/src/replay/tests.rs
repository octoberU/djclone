use super::*;
use crate::{Chart, Compiled, EffectZone, FaderChange, Note, NoteKind, PPQ, Rules, ScratchDir, Span, TempoMap};
use crate::{Stats, perfect_run};
use std::sync::Arc;

/// Small and repeatable.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }
}

fn chart(beats: i32) -> Arc<Compiled> {
    let lanes = Lane::ALL;
    let mut notes = vec![];
    for b in 2..beats {
        let kind = match b % 16 {
            4 => NoteKind::Hold { len: 2 * PPQ },
            8 => NoteKind::Scratch { len: PPQ, step: PPQ / 4, dir: ScratchDir::Any },
            10 => NoteKind::FreeScratch { len: PPQ },
            12 => NoteKind::SlowScratch { len: 2 * PPQ, dir: ScratchDir::Down },
            5 | 6 | 13 | 14 => continue,
            _ => NoteKind::Tap,
        };
        let lane = if kind == NoteKind::Tap { lanes[b as usize % 3] } else { Lane::Blue };
        notes.push(Note { tick: b * PPQ, lane, kind });
    }
    let fader = (0..beats / 16)
        .flat_map(|i| [(i * 16 + 7, FaderPos::Right), (i * 16 + 15, FaderPos::Center)])
        .map(|(b, pos)| FaderChange { tick: b * PPQ, pos })
        .collect();
    let spans = |at: i32| (0..beats / 32).map(move |i| Span { tick: (i * 32 + at) * PPQ, len: 4 * PPQ });
    let effects = spans(16).map(|span| EffectZone { span, ..Default::default() }).collect();
    let mut c = Chart { notes, fader, euphoria: spans(0).collect(), effects, ..Default::default() };
    c.normalize();
    Arc::new(c.compile(&TempoMap::constant(127.3, 0.0137)).unwrap())
}

fn rules() -> Rules {
    Rules { rewind_streak: 12, ..Rules::default() }
}

/// Plays like a person on a real deck: never exact, sometimes wrong, and seen by the game in frames of any length.
/// Returns the final state, the replay and the number of rewinds.
fn play(chart: &Arc<Compiled>, seed: u64, frame: f64) -> (Stats, Replay, usize) {
    let mut dice = Dice(seed * 7919 + 1);
    let mut inputs = vec![];
    for i in perfect_run(chart) {
        if dice.next() < 0.03 {
            continue;
        }
        let time = i.time + dice.range(-0.03, 0.03);
        match i.action {
            // The deck repeats the speed every 4 ms.
            Action::Motion(m) => {
                inputs.extend((0..6).map(|k| Input { time: time + k as f64 * 0.004, action: Action::Motion(m) }));
                inputs.push(Input { time: time + 0.024, action: Action::Motion(0) });
            }
            _ => inputs.push(Input { time, ..i }),
        }
    }
    for t in (0..chart.end as i32).step_by(9) {
        inputs.push(Input { time: t as f64 + dice.next(), action: Action::Euphoria });
        inputs.push(Input { time: t as f64 + dice.next(), action: Action::Rewind });
    }
    inputs.sort_by(|a, b| a.time.total_cmp(&b.time));

    let mut s = Session::new(chart.clone(), rules());
    let mut rec = Recorder::default();
    rec.input(&mut s, Input { time: -2.6, action: Action::Fader(FaderPos::Center) });
    let (mut now, mut next, mut rewinds) = (-2.6, 0, 0);
    while !s.finished() {
        now += frame * dice.range(0.3, 2.0);
        // Some inputs only arrive after the judge has passed them.
        let seen = now - dice.range(0.0, 0.012);
        while let Some(&i) = inputs.get(next).filter(|i| i.time <= seen) {
            next += 1;
            let before = s.rewinds();
            rec.input(&mut s, i);
            if i.action == Action::Rewind && s.rewinds() < before {
                rewinds += 1;
                now = s.time();
                next = inputs.partition_point(|i| i.time < now);
                break;
            }
        }
        if dice.next() < 0.002 {
            let time = s.time();
            rec.rest(&mut s, time);
        }
        rec.advance(&mut s, now - 0.004);
    }
    (s.stats(), rec.finish(), rewinds)
}

#[test]
fn a_replay_has_exactly_the_same_result() {
    let chart = chart(200);
    let (mut rewinds, mut late, mut scores) = (0, 0, std::collections::BTreeSet::new());
    for seed in 0..40 {
        let frame = [0.001, 1.0 / 240.0, 1.0 / 60.0, 0.05][seed as usize % 4];
        let (stats, replay, back) = play(&chart, seed, frame);
        rewinds += back;
        late += replay.steps.iter().filter(|s| s.judged.is_some()).count();
        scores.insert(stats.score);

        let mut s = Session::new(chart.clone(), rules());
        replay.run(&mut s);
        assert_eq!(s.stats(), stats, "seed {seed}, at once");

        // Watched at other frame rates.
        for frame in [0.0021, 1.0 / 60.0, 0.04] {
            let mut s = Session::new(chart.clone(), rules());
            let mut p = Playback::new(replay.clone());
            let mut now = -2.6;
            while !s.finished() {
                now += frame;
                if p.advance(&mut s, now) {
                    now = s.time();
                }
            }
            assert_eq!(s.stats(), stats, "seed {seed}, frames of {frame}");
        }
    }
    assert!(rewinds > 10 && late > 100 && scores.len() > 30, "{rewinds} {late} {}", scores.len());
}

#[test]
fn a_steady_platter_is_two_steps_and_counts_like_the_deck() {
    let kind = NoteKind::SlowScratch { len: 4 * PPQ, dir: ScratchDir::Up };
    let chart = Chart { notes: vec![Note { tick: 2 * PPQ, lane: Lane::Blue, kind }], ..Default::default() };
    let chart = Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
    let mut inputs = vec![(0.98, Action::Down(Lane::Blue))];
    inputs.extend((0..500).map(|i| (1.0 + i as f64 * 0.004, Action::Motion(3))));
    inputs.extend([(3.0, Action::Motion(0)), (3.01, Action::Up(Lane::Blue))]);
    let (mut direct, mut recorded) =
        (Session::new(chart.clone(), Rules::default()), Session::new(chart.clone(), Rules::default()));
    let mut rec = Recorder::default();
    for (time, action) in inputs {
        direct.input(Input { time, action });
        rec.input(&mut recorded, Input { time, action });
    }
    direct.advance(4.0);
    rec.advance(&mut recorded, 4.0);
    assert_eq!(recorded.stats(), direct.stats());
    assert_eq!(rec.finish().len(), 4);
}

#[test]
fn bytes_keep_everything_and_damage_is_noticed() {
    let (_, replay, _) = play(&chart(200), 3, 1.0 / 60.0);
    let bytes = replay.to_bytes();
    assert_eq!(Replay::from_bytes(&bytes), Some(replay.clone()));
    assert_eq!(Replay::from_bytes(&Replay::default().to_bytes()), Some(Replay::default()));
    for len in 0..bytes.len() {
        assert_eq!(Replay::from_bytes(&bytes[..len]), None, "cut at {len}");
    }
    // Whatever is in the file, reading it must not panic.
    let mut dice = Dice(5);
    for _ in 0..3000 {
        let mut bad = bytes.clone();
        for _ in 0..3 {
            let at = (dice.next() * bad.len() as f64) as usize;
            bad[at] = (dice.next() * 256.0) as u8;
        }
        _ = Replay::from_bytes(&bad);
    }
    assert_eq!(Replay::from_bytes(&[0xff; 64]), None);
}
