//! FSGMUB and XMK share a big-endian event table. Times are in four-beat bars.
//! Event reference: shockdude/djhtools, djh_fsgmub_csv_convert/README.txt.
use super::image::be;
use anyhow::{Result, ensure};
use djc_core::{
    AutoFade, Chart, Effect, EffectZone, FaderChange, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Span, Spike,
    Tick,
};
use std::collections::HashMap;

pub(super) struct Decoded {
    pub chart: Chart,
    /// Samples in freestyle sections, by tick and lane.
    pub cues: HashMap<(Tick, usize), u32>,
    /// Where the players of a battle mix change.
    pub switches: Vec<Tick>,
}

/// A crossfade or spike. Each lasts until the next one.
struct Move {
    span: Span,
    pos: FaderPos,
    spike: bool,
}

fn ticks(data: &[u8]) -> Result<Tick> {
    let t = f32::from_bits(be(data)) * (PPQ * 4) as f32;
    ensure!(t.is_finite() && t.abs() <= djc_core::chart::MAX_TICK as f32, "invalid chart time");
    Ok(t.round() as Tick)
}

pub(super) fn decode(bytes: &[u8], sequel: bool, samples: &HashMap<u32, Lane>) -> Result<Decoded> {
    ensure!(bytes.len() >= 16 && matches!(be(bytes), 1 | 2), "unrecognized disc chart");
    let count = be(&bytes[8..]) as usize;
    ensure!(count <= (bytes.len() - 16) / 16, "incomplete disc chart");
    let mut chart = Chart::default();
    let mut effects = HashMap::new();
    let mut cues = HashMap::new();
    let mut switches = vec![];
    let (mut moves, mut automatic) = (vec![], vec![]);
    let lanes = [Lane::Green, Lane::Blue, Lane::Red];
    for event in bytes[16..].as_chunks::<16>().0.iter().take(count) {
        let kind = be(&event[4..]);
        let tick = ticks(event)?;
        if tick < 0 {
            continue;
        }
        let len = ticks(&event[8..])?.max(1);
        let span = Span { tick, len };
        let extra = be(&event[12..]);
        let note = |lane, kind| Note { tick, lane, kind };
        match kind {
            0..=2 => {
                let kind_of_tap = if sequel && len > PPQ / 4 { NoteKind::Hold { len } } else { NoteKind::Tap };
                chart.notes.push(note(lanes[kind as usize], kind_of_tap));
            }
            3..=8 => {
                let lane = if kind % 2 == 1 { Lane::Green } else { Lane::Blue };
                let dir = match kind {
                    3 | 4 => ScratchDir::Up,
                    5 | 6 => ScratchDir::Down,
                    _ => ScratchDir::Any,
                };
                let scratch = if sequel && dir != ScratchDir::Any && len > PPQ / 4 {
                    NoteKind::SlowScratch { len, dir }
                } else {
                    NoteKind::Scratch { len, step: len.min(PPQ / 2), dir }
                };
                chart.notes.push(note(lane, scratch));
            }
            9..=11 => {
                let pos = [FaderPos::Right, FaderPos::Center, FaderPos::Left][kind as usize - 9];
                moves.push(Move { span, pos, spike: false });
            }
            12..=14 | 22 | 50 => {
                let lane = lanes.get(kind as usize - 12).copied();
                chart.effects.push(EffectZone { span, lane, effect: Effect::Filter });
            }
            15 => chart.euphoria.push(span),
            16 => {
                let lane = samples.get(&extra).copied().unwrap_or(Lane::Red);
                cues.insert((tick, lane.index()), extra);
                let kind = if lane == Lane::Red { NoteKind::Freestyle { len } } else { NoteKind::FreeScratch { len } };
                chart.notes.push(note(lane, kind));
            }
            17 => chart.free_fader.push(span),
            31 if sequel => chart.mix_green.push(span),
            32 if sequel => chart.mix_blue.push(span),
            27..=29 => {
                let pos = [FaderPos::Left, FaderPos::Right, FaderPos::Center][kind as usize - 27];
                moves.push(Move { span, pos, spike: true });
            }
            // Every difficulty has the crossfades of Expert. These say which ones the game makes for the player: DJ Hero
            // marks stretches, on Easy the whole song, and DJ Hero 2 each move. Found by comparing all charts.
            23 if sequel => automatic.push(span),
            51 if !sequel => automatic.push(span),
            0x06000000..=0x06000009 => {
                let effect = match kind & 0xff {
                    0 => Effect::BeatRoll,
                    1 => Effect::BitReduction,
                    2 => Effect::Wah,
                    3 => Effect::RingMod,
                    4 => Effect::Stutter,
                    5 => Effect::Flanger,
                    6 => Effect::Robot,
                    7 => Effect::BeatRollAdvance,
                    9 => Effect::Delay,
                    _ => Effect::Filter,
                };
                effects.insert(tick, effect);
            }
            26 if sequel => switches.push(tick),
            0x09ffffff => chart.sections.push(tick),
            _ => {} // Visual and vocal cues and the beat grid.
        }
    }
    for zone in &mut chart.effects {
        if let Some(&effect) = effects.get(&zone.span.tick) {
            zone.effect = effect;
        }
    }
    share(&mut chart, moves, &automatic, sequel);
    normalize(&mut chart);
    switches.sort_unstable();
    Ok(Decoded { chart, cues, switches })
}

/// Gives each move to the player or to the game.
fn share(chart: &mut Chart, moves: Vec<Move>, automatic: &[Span], sequel: bool) {
    // Some marks are a little off. The shortest moves are four times as long.
    const SLACK: Tick = PPQ / 32;
    let marked =
        |s: Span| automatic.iter().any(|a| a.tick <= s.tick + SLACK && s.tick + s.len <= a.tick + a.len + SLACK);
    // DJ Hero 2 hardly ever marks the middle. If that is all that is left, the player does not need the crossfader.
    let unused = !automatic.is_empty() && moves.iter().all(|m| m.pos == FaderPos::Center || marked(m.span));
    let moves = if sequel || unused { moves } else { find_spikes(moves, |m| marked(m.span)) };
    let mut moves = moves;
    moves.sort_by_key(|m| m.span.tick);
    let own = |m: &Move| !unused && !marked(m.span);
    let mut rest = FaderPos::Center;
    for (i, m) in moves.iter().enumerate() {
        let Move { span, pos, spike } = *m;
        let change = FaderChange { tick: span.tick, pos };
        if !own(m) {
            chart.auto_fader.push(AutoFade { span, pos });
        } else if !spike {
            chart.fader.push(change);
            rest = pos;
        } else {
            // The crossfader goes from side to side in a row of them. The lanes rest in the middle then, as in footage
            // of the original, and only stay at the side for a single one that comes back there.
            let next = moves.get(i + 1).filter(|n| own(n));
            let leaves = next.is_some_and(|n| n.spike || n.pos != rest);
            if sequel && leaves && pos != rest && rest != FaderPos::Center && pos != FaderPos::Center {
                chart.fader.push(FaderChange { tick: span.tick, pos: FaderPos::Center });
                rest = FaderPos::Center;
            }
            chart.spikes.push(Spike { tick: span.tick, pos, len: span.len });
        }
    }
}

/// The first game has no spikes, it writes them as two crossfades, over and straight back. In the second one, which has
/// both, no crossfade is taken back within a quarter of a beat. The moves that the game makes stay as they are.
fn find_spikes(mut moves: Vec<Move>, automatic: impl Fn(&Move) -> bool) -> Vec<Move> {
    moves.sort_by_key(|m| m.span.tick);
    let mut out: Vec<Move> = Vec::with_capacity(moves.len());
    // Where the crossfader is apart from spikes, and since when.
    let mut home: Option<(FaderPos, Tick, bool)> = None;
    let mut moves = moves.into_iter().peekable();
    while let Some(mut m) = moves.next() {
        let own = !automatic(&m);
        if !m.spike
            && own
            && let Some((pos, since, true)) = home
            && let Some(back) = moves.peek().filter(|b| !b.spike && b.pos == pos && !automatic(b))
        {
            let away = back.span.tick - m.span.tick;
            if pos != m.pos && away < PPQ / 4 && away <= back.span.len && away <= m.span.tick - since {
                m.spike = true;
                out.push(m);
                moves.next();
                continue;
            }
        }
        if !m.spike {
            home = Some((m.pos, m.span.tick, own));
        }
        out.push(m);
    }
    out
}

fn normalize(chart: &mut Chart) {
    // Adjacent events sometimes overlap, especially after rounding fractional ticks.
    chart.notes.sort_by_key(|n| (n.tick, n.lane.index(), n.kind.is_free()));
    chart.notes.dedup_by_key(|n| (n.tick, n.lane.index()));
    let mut next = [Tick::MAX; 3];
    for n in chart.notes.iter_mut().rev() {
        let gap = std::mem::replace(&mut next[n.lane.index()], n.tick) - n.tick;
        match &mut n.kind {
            NoteKind::Tap => {}
            NoteKind::Scratch { len, step, .. } => {
                *len = gap.min(*len);
                *step = gap.min(*step);
            }
            NoteKind::Hold { len }
            | NoteKind::Freestyle { len }
            | NoteKind::SlowScratch { len, .. }
            | NoteKind::FreeScratch { len } => *len = gap.min(*len),
        }
    }
    chart.fader.sort_by_key(|f| f.tick);
    chart.fader.dedup_by_key(|f| f.tick);
    chart.normalize();
    chart.spikes.dedup_by_key(|s| s.tick);
    let fader = &chart.fader;
    chart.spikes.retain(|s| {
        let same = fader.binary_search_by_key(&s.tick, |f| f.tick);
        same.is_err() || s.pos != FaderPos::Center && same.is_ok_and(|i| fader[i].pos == FaderPos::Center)
    });
    chart.auto_fader.dedup_by_key(|a| a.span.tick);
    trim(chart.auto_fader.iter_mut().rev().map(|a| &mut a.span));
    chart.effects.dedup_by_key(|e| e.span.tick);
    trim(chart.effects.iter_mut().rev().map(|e| &mut e.span));
    for spans in [&mut chart.euphoria, &mut chart.free_fader, &mut chart.mix_green, &mut chart.mix_blue] {
        spans.dedup_by_key(|s| s.tick);
        trim(spans.iter_mut().rev());
    }
}

fn trim<'a>(reverse: impl Iterator<Item = &'a mut Span>) {
    let mut next = Tick::MAX;
    for span in reverse {
        span.len = span.len.min(next - span.tick);
        next = span.tick;
    }
}
