//! The moves. Each is one idea in loops of a bar, with room between them.

use super::take::{Act, B, G, Take};
use crate::mix::Part::{Other, Vocals};
use djc_core::{Effect, FaderPos, ScratchDir::Down, ScratchDir::Up};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Move {
    SwapScratch,
    SamplesAndFader,
    CutAndScratch,
    ScratchBreak,
    Juggle,
    Question,
    Flicks,
    Drop,
    OffBeat,
    Ride,
    Riff,
    Blend,
    Stop,
    Shout,
    Free,
    Mix,
}

use Move::*;

impl Move {
    pub const ALL: [Move; 16] = [
        SwapScratch,
        SamplesAndFader,
        CutAndScratch,
        ScratchBreak,
        Juggle,
        Question,
        Flicks,
        Drop,
        OffBeat,
        Ride,
        Riff,
        Blend,
        Stop,
        Shout,
        Free,
        Mix,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SwapScratch => "Swap scratch",
            SamplesAndFader => "Samples over the fader",
            CutAndScratch => "Cut and scratch",
            ScratchBreak => "Scratch break",
            Juggle => "Juggle",
            Question => "Question and answer",
            Flicks => "Flicks",
            Drop => "Drop out and land",
            OffBeat => "Off-beat swap",
            Ride => "Ride",
            Riff => "Three-note riff",
            Blend => "Long blend",
            Stop => "Stop and scratch",
            Shout => "Shout in the gap",
            Free => "Freestyle",
            Mix => "Free mix",
        }
    }

    /// The energy of the music it is made for, from 0 for a quiet part to 2 for a peak.
    pub(super) fn suits(self) -> f32 {
        match self {
            SwapScratch => 2.0,
            SamplesAndFader => 1.6,
            CutAndScratch => 1.3,
            ScratchBreak => 1.6,
            Juggle => 1.8,
            Question => 0.6,
            Flicks => 1.4,
            Drop => 1.1,
            OffBeat => 1.7,
            Ride => 0.2,
            Riff => 1.0,
            Blend => 0.0,
            Stop => 1.0,
            Shout => 0.7,
            Free => 1.2,
            Mix => 0.9,
        }
    }

    pub(super) fn run(self, t: &mut Take) {
        match self {
            SwapScratch => swap_scratch(t),
            SamplesAndFader => samples_and_fader(t),
            CutAndScratch => cut_and_scratch(t),
            ScratchBreak => scratch_break(t),
            Juggle => juggle(t),
            Question => question(t),
            Flicks => flicks(t),
            Drop => drop_out(t),
            OffBeat => off_beat(t),
            Ride => ride(t),
            Riff => riff(t),
            Blend => blend(t),
            Stop => stop(t),
            Shout => shout(t),
            Free => freestyle(t),
            Mix => free_mix(t),
        }
    }
}

/// Both songs, for the last bar.
fn land(t: &mut Take) {
    t.play(G, 48, 16);
    t.play_part(B, Other, 48, 16);
}

fn swap_scratch(t: &mut Take) {
    t.beat(0, 64);
    t.go(0, G, 1, None);
    t.rub(G, 0, 8, 0, &[]);
    t.go(8, B, 1, None);
    t.rub(B, 8, 8, 2, &[]);
    t.go(16, G, 1, None);
    t.rub(G, 16, 8, 1, &[]);
    t.go(24, B, 1, None);
    if t.e > 0 {
        t.rub(B, 24, 8, 2, &[]);
    } else {
        t.play(B, 24, 8);
    }
    if t.e == 2 {
        for (i, lane) in [G, B, G, B].into_iter().enumerate() {
            let (at, second) = (32 + i as i32 * 4, i % 2 == 1);
            t.go(at, lane, if second { 3 } else { 1 }, None);
            t.rub(lane, at, 4, if second { 3 } else { 2 }, &[]);
        }
    } else {
        t.go(32, G, 1, None);
        t.rub(G, 32, 8, 1, &[]);
        t.go(40, B, 2, None);
        t.play(B, 40, 8);
    }
    t.open(48, 1, Some(0));
    land(t);
}

fn samples_and_fader(t: &mut Take) {
    t.beat(0, 64);
    for (b, lane) in [G, B, G].into_iter().enumerate() {
        let k = b as i32 * 16;
        t.go(k, lane, 1, None);
        t.play(lane, k, 16);
        if lane == G {
            t.shout(&[k + 8, k + 12], 3, b, 2);
        } else if t.e > 0 {
            t.shout(&[k + 8, k + 12], 3, 1, 3);
        }
    }
    t.open(48, 1, Some(0));
    land(t);
}

fn cut_and_scratch(t: &mut Take) {
    let (a, b) = t.leader((0..48).step_by(4));
    t.beat(0, 64);
    for i in 0..3 {
        let (k, middle) = (i * 16, i == 1);
        if middle && t.e < 2 {
            t.play(a, k, 16);
            continue;
        }
        let lo = if middle { 3 } else { 1 };
        t.play(a, k, 8);
        t.tap(k, a, if middle { 3 } else { 2 });
        t.go(k + 8, b, lo, None);
        t.rub(b, k + 8, 4, if middle { 3 } else { 0 }, &[]);
        t.play(b, k + 12, 4);
        t.go(k + 16, a, lo, None);
    }
    t.play(a, 48, 16);
    t.tap(48, a, 0);
}

fn scratch_break(t: &mut Take) {
    let lane = if t.index().is_multiple_of(2) { G } else { B };
    let under = t.opposite(lane);
    t.beat(0, 64);
    t.play(under, 0, 48);
    for k in [0, 32] {
        t.tap(k, under, 2);
        t.rub(lane, k + 4, 8, 0, &[(0, 2, Down), (2, 1, Up), (3, 1, Down), (6, 2, Up)]);
    }
    if t.e > 0 {
        t.shout(&[24, 28], 3, 1, 3);
    }
    t.go(48, lane, 1, Some(0));
    t.play(lane, 48, 16);
    t.shout(&[60], 3, 1, 0);
}

fn juggle(t: &mut Take) {
    t.beat(0, 64);
    for (i, lane) in [G, B, G, B].into_iter().enumerate() {
        let k = i as i32 * 8;
        t.go(k, lane, 1, Some(if lane == G { 0 } else { 3 }));
        t.play(lane, k, 8);
    }
    if t.e > 0 {
        for (i, lane) in [G, B, G, B].into_iter().enumerate() {
            let k = 32 + i as i32 * 4;
            t.go(k, lane, if t.e == 2 { 2 } else { 3 }, None);
            t.play(lane, k, 4);
        }
    } else {
        t.go(32, G, 1, None);
        t.play(G, 32, 16);
    }
    t.open(48, 1, Some(0));
    land(t);
}

fn question(t: &mut Take) {
    t.beat(0, 64);
    for (i, lane) in [G, B, G, B].into_iter().enumerate() {
        let (k, last) = (i as i32 * 16, i == 3);
        t.go(k, lane, 1, None);
        t.play(lane, k, if last { 8 } else { 16 });
        if lane == G {
            t.tap(k, lane, 0);
            for x in t.hits(lane, k + 3, 13, 1 + (t.e > 0) as usize, 5) {
                t.tap(x, lane, if x % 4 == 0 { 1 } else { 2 });
            }
        }
        if last {
            t.rub(lane, k + 8, if t.e > 0 { 8 } else { 4 }, 0, &[]);
        }
    }
}

fn flicks(t: &mut Take) {
    t.beat(0, 64);
    for k in [0, 32] {
        t.play_part(G, Other, k, 16);
        t.play(B, k, 16);
        t.held_sample(k, 12, t.index());
        for (x, lo) in [(4, 2), (8, 2), (6, 3)].into_iter().take(2 + (t.e == 2) as usize) {
            t.add(Act::Spike(FaderPos::Left), k + x, G, 0, lo, 3);
        }
    }
    t.go(16, G, 1, None);
    t.play(G, 16, 16);
    t.open(32, 1, None);
    t.go(48, B, 1, Some(2));
    t.play(B, 48, 16);
}

fn drop_out(t: &mut Take) {
    t.go(0, G, 1, Some(0));
    t.play(G, 0, 16);
    for x in t.hits(G, 6, 10, 1, 4) {
        t.tap(x, G, 2);
    }
    t.shout(&[16, 20], 3, 0, 1);
    if t.e == 2 {
        t.shout(&[24], 3, 0, 0);
        t.shout(&[28, 30], 2, 0, 3);
    } else {
        t.shout(&[24, 28], 3, 0, 1);
    }
    t.beat(32, 32);
    t.open(32, 1, Some(0));
    t.play(G, 32, 32);
    t.play_part(B, Other, 32, 32);
    t.tap(48, G, 2);
}

fn off_beat(t: &mut Take) {
    t.beat(0, 64);
    for i in 0..3 {
        let (k, middle) = (i * 16, i == 1);
        t.go(k, B, 1, Some(if middle { 3 } else { 0 }));
        t.play(B, k, 6);
        t.go(k + 6, G, 2, None);
        t.play(G, k + 6, 10);
        if !middle || t.e == 2 {
            t.shout(&[k + 12], 3, 1, 0);
        }
    }
    t.open(48, 1, None);
    land(t);
    t.tap(48, B, 1);
}

fn ride(t: &mut Take) {
    t.beat(0, 64);
    t.play_part(G, Vocals, 0, 56);
    t.play_part(B, Other, 0, 64);
    t.add(Act::Effect(Effect::Wah), 0, G, 28, 0, 3);
    t.tap(0, G, 0);
    for x in t.hits(G, 32, 16, 1, 4) {
        t.tap(x, G, 1);
    }
    t.rub(G, 56, 8, 0, &[]);
}

fn riff(t: &mut Take) {
    const RIFFS: [&[i32]; 4] = [&[0, 6, 12], &[0, 4, 10], &[0, 6, 10], &[0, 8, 12]];
    t.beat(0, 64);
    let (lane, answer) = t.leader((0..16).step_by(2).chain((32..48).step_by(2)));
    let notes = t.best(&RIFFS, lane);
    for b in 0..4 {
        let k = b * 16;
        let now = if b % 2 == 0 { lane } else { answer };
        t.go(k, now, 1, None);
        t.play(now, k, if b == 3 && t.e == 2 { 8 } else { 16 });
        for &x in notes.iter().filter(|_| b % 2 == 0) {
            t.tap(
                k + x,
                lane,
                if x == 0 {
                    0
                } else if x % 4 > 0 {
                    2
                } else {
                    1
                },
            );
        }
    }
    if t.e == 2 {
        t.rub(answer, 56, 4, 2, &[]);
        t.play(answer, 60, 4);
    }
}

fn blend(t: &mut Take) {
    t.beat(0, 64);
    t.go(0, G, 1, Some(0));
    t.play(G, 0, 32);
    t.add(Act::Effect(Effect::Filter), 8, G, 23, 0, 3);
    t.go(32, B, 1, Some(0));
    t.play(B, 32, 32);
    if t.e > 0 {
        t.shout(&[56], 3, 0, 0);
    }
}

fn stop(t: &mut Take) {
    t.beat(0, 48);
    t.play(G, 0, 48);
    t.play_part(B, Other, 0, 48);
    t.tap(0, G, 0);
    t.tap(16, B, 1);
    t.shout(&[24], 3, 1, 0);
    t.tap(32, G, 2);
    t.shout(&[40], 3, 1, 0);
    t.go(48, G, 1, None);
    t.rub(G, 48, 12, 0, &[]);
}

fn shout(t: &mut Take) {
    for (b, lane) in [G, G, B, B].into_iter().enumerate() {
        let (k, len) = (b as i32 * 16, if b % 2 == 0 { 16 } else { 12 });
        t.beat(k, len);
        t.play(lane, k, len);
    }
    t.go(0, G, 1, None);
    t.go(32, B, 1, Some(2));
    for k in [28, 60] {
        t.shout(&[k], 3, 0, 0);
    }
    if t.e == 2 {
        t.shout(&[12], 3, 0, 0);
        t.shout(&[44], 3, 0, 0);
    }
}

fn freestyle(t: &mut Take) {
    t.beat(0, 64);
    t.go(0, G, 1, Some(0));
    t.play(G, 0, 32);
    for x in t.hits(G, 6, 22, 1 + (t.e > 0) as usize, 8) {
        t.tap(x, G, if x % 4 == 0 { 1 } else { 2 });
    }
    // Song B below, without its voice.
    t.go(32, B, 1, None);
    t.play_part(B, Other, 32, 16);
    t.free(32, 16, 0);
    t.open(48, 1, Some(0));
    land(t);
}

fn free_mix(t: &mut Take) {
    t.beat(0, 64);
    t.go(0, G, 1, Some(0));
    t.play(G, 0, 16);
    t.mix(16, 32);
    // Easy leaves the crossfader alone.
    for k in [16, 32] {
        t.add(Act::Tap, k, G, 0, 0, 0);
    }
    t.open(48, 1, Some(0));
    land(t);
}
