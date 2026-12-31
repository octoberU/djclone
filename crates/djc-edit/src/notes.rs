//! Edits to a single chart, checked against the rules of DJ Hero 2.
//!
//! Nothing is changed in place. Every function returns the resulting chart, so the editor can preview an edit with the
//! same code that applies it.
//!
//! Older charts may already break a rule. An edit is only refused for mistakes it adds.

use djc_core::chart::MAX_TICK;
use djc_core::{
    Chart, Effect, EffectZone, FaderChange, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Span, Spike, Tick,
};
use std::collections::{HashMap, HashSet};

/// Identifies something in a chart by its position, so it stays valid when other items are added or removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Note(Tick, Lane),
    Fade(Tick),
    /// A quick crossfade over and back.
    Spike(Tick),
    Phrase(Phrase, Tick),
}

/// Kinds of marked spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phrase {
    Euphoria,
    Effects,
    /// Where the crossfader is free.
    Mixing,
    GreenCue,
    BlueCue,
}

impl Phrase {
    pub const ALL: [Phrase; 5] = [Phrase::Euphoria, Phrase::Effects, Phrase::Mixing, Phrase::GreenCue, Phrase::BlueCue];

    pub fn of(self, chart: &Chart) -> Vec<Span> {
        match self {
            Phrase::Euphoria => chart.euphoria.clone(),
            Phrase::Effects => chart.effects.iter().map(|e| e.span).collect(),
            Phrase::Mixing => chart.free_fader.clone(),
            Phrase::GreenCue => chart.mix_green.clone(),
            Phrase::BlueCue => chart.mix_blue.clone(),
        }
    }
    fn of_mut(self, chart: &mut Chart) -> Vec<&mut Span> {
        match self {
            Phrase::Euphoria => chart.euphoria.iter_mut().collect(),
            Phrase::Effects => chart.effects.iter_mut().map(|e| &mut e.span).collect(),
            Phrase::Mixing => chart.free_fader.iter_mut().collect(),
            Phrase::GreenCue => chart.mix_green.iter_mut().collect(),
            Phrase::BlueCue => chart.mix_blue.iter_mut().collect(),
        }
    }
    fn retain(self, chart: &mut Chart, keep: impl Fn(&Span) -> bool) {
        match self {
            Phrase::Euphoria => chart.euphoria.retain(keep),
            Phrase::Effects => chart.effects.retain(|e| keep(&e.span)),
            Phrase::Mixing => chart.free_fader.retain(keep),
            Phrase::GreenCue => chart.mix_green.retain(keep),
            Phrase::BlueCue => chart.mix_blue.retain(keep),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mistake {
    /// Red is the sample lane and cannot be scratched.
    RedScratch,
    /// Only red plays samples.
    NoSample,
    Overlap,
    /// Only red taps can be played during a scratch.
    Busy,
    /// Only red can be played where the crossfader is free.
    Mixed,
    /// The crossfader mutes the lane.
    Silent,
    PhraseOverlap,
    /// A spike to where the crossfader already is.
    There,
    /// Two moves of the crossfader at once.
    Crossed,
    Outside,
}

impl Mistake {
    pub fn words(self) -> &'static str {
        match self {
            Mistake::RedScratch => "Red cannot be scratched",
            Mistake::NoSample => "Freestyle is for red",
            Mistake::Overlap => "Overlaps a note in this lane",
            Mistake::Busy => "Only red taps go with a scratch",
            Mistake::Mixed => "Only red goes with a free crossfader",
            Mistake::Silent => "The crossfader silences this lane",
            Mistake::PhraseOverlap => "Overlaps another phrase",
            Mistake::There => "The crossfader is already there",
            Mistake::Crossed => "The crossfader already moves here",
            Mistake::Outside => "Outside the song",
        }
    }
}

/// The chart after an edit, and the edited items at their new positions.
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub chart: Chart,
    pub items: Vec<Item>,
}

/// An edit that breaks a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub why: Mistake,
    /// Only the edited items, where they would have ended up.
    pub tried: Chart,
}

/// A broken rule, with the item that breaks it and the one it collides with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Broken {
    pub item: Item,
    pub with: Option<Item>,
    pub mistake: Mistake,
}

pub fn item(n: &Note) -> Item {
    Item::Note(n.tick, n.lane)
}

/// First tick after a note. A tap takes up one tick.
fn end(n: &Note) -> Tick {
    n.tick.saturating_add(n.kind.len().max(1))
}

/// The rule two notes break by being in the same chart.
fn clash(a: &Note, b: &Note) -> Option<Mistake> {
    if end(a) <= b.tick || end(b) <= a.tick {
        return None;
    }
    if a.lane == b.lane {
        return Some(Mistake::Overlap);
    }
    let red_tap = |n: &Note| n.lane == Lane::Red && (n.kind == NoteKind::Tap || n.kind.is_free());
    ((a.kind.scratches() || b.kind.scratches()) && !red_tap(a) && !red_tap(b)).then_some(Mistake::Busy)
}

fn alone(n: &Note) -> Option<Mistake> {
    if n.tick < 0 || end(n) > MAX_TICK {
        return Some(Mistake::Outside);
    }
    match n.kind {
        NoteKind::Freestyle { .. } => (n.lane != Lane::Red).then_some(Mistake::NoSample),
        _ => (n.lane == Lane::Red && n.kind.scratches()).then_some(Mistake::RedScratch),
    }
}

pub fn fader_at(chart: &Chart, tick: Tick) -> FaderPos {
    crate::mix::fader_at(&chart.fader, tick)
}

fn silent(chart: &Chart, n: &Note) -> bool {
    let during = chart.fader.iter().filter(|f| f.tick > n.tick && f.tick < end(n));
    !fader_at(chart, n.tick).lane_audible(n.lane) || during.into_iter().any(|f| !f.pos.lane_audible(n.lane))
}

/// The zone with a free crossfader that a green or blue note is in.
fn mixed(chart: &Chart, n: &Note) -> Option<Item> {
    let zone = chart.free_fader.iter().find(|s| n.lane != Lane::Red && s.tick < end(n) && n.tick < s.tick + s.len);
    zone.map(|s| Item::Phrase(Phrase::Mixing, s.tick))
}

/// All broken rules in a chart. The notes have to be sorted.
pub fn mistakes(chart: &Chart) -> Vec<Broken> {
    let mut found = vec![];
    // The note with the latest end so far in each lane.
    let mut held: [Option<&Note>; 3] = [None; 3];
    for n in &chart.notes {
        let me = item(n);
        found.extend(alone(n).map(|mistake| Broken { item: me, with: None, mistake }));
        if let Some(zone) = mixed(chart, n) {
            found.push(Broken { item: me, with: Some(zone), mistake: Mistake::Mixed });
        } else if silent(chart, n) {
            found.push(Broken { item: me, with: None, mistake: Mistake::Silent });
        }
        found.extend(
            held.iter()
                .flatten()
                .filter_map(|h| clash(h, n).map(|mistake| Broken { item: me, with: Some(item(h)), mistake })),
        );
        let longest = &mut held[n.lane.index()];
        if longest.is_none_or(|h| end(h) < end(n)) {
            *longest = Some(n);
        }
    }
    found
}

pub fn fits(chart: &Chart, note: &Note) -> Result<(), Mistake> {
    let wrong = alone(note)
        .or_else(|| chart.notes.iter().find_map(|n| clash(n, note)))
        .or_else(|| mixed(chart, note).map(|_| Mistake::Mixed))
        .or_else(|| silent(chart, note).then_some(Mistake::Silent));
    wrong.map_or(Ok(()), Err)
}

pub fn place(chart: &Chart, note: Note) -> Result<Edit, Refused> {
    fits(chart, &note).map_err(|why| Refused { why, tried: Chart { notes: vec![note], ..Default::default() } })?;
    let mut chart = chart.clone();
    chart.notes.push(note);
    chart.normalize();
    Ok(Edit { chart, items: vec![item(&note)] })
}

/// Adds the notes that fit. Also returns how many did not, and the reason for the first.
pub fn place_all(chart: &Chart, notes: &[Note]) -> (Edit, Option<(usize, Mistake)>) {
    let mut chart = chart.clone();
    let mut items = vec![];
    let mut refused: Option<(usize, Mistake)> = None;
    for n in notes {
        match fits(&chart, n) {
            Ok(()) => {
                chart.notes.push(*n);
                items.push(item(n));
            }
            Err(why) => refused = Some(refused.map_or((1, why), |(count, first)| (count + 1, first))),
        }
    }
    chart.normalize();
    (Edit { chart, items }, refused)
}

pub fn remove(chart: &Chart, items: &[Item]) -> Chart {
    let gone: HashSet<Item> = items.iter().copied().collect();
    let mut chart = chart.clone();
    chart.notes.retain(|n| !gone.contains(&item(n)));
    let before = chart.fader.clone();
    chart.fader.retain(|f| !gone.contains(&Item::Fade(f.tick)));
    chart.spikes.retain(|s| !gone.contains(&Item::Spike(s.tick)));
    turn_spikes(&before, &mut chart);
    for p in Phrase::ALL {
        p.retain(&mut chart, |s| !gone.contains(&Item::Phrase(p, s.tick)));
    }
    chart.normalize();
    chart
}

/// After a change of the crossfader, some spikes would lead to where it already is. They lead to where it was instead.
fn turn_spikes(before: &[FaderChange], chart: &mut Chart) {
    for s in &mut chart.spikes {
        if crate::mix::fader_at(&chart.fader, s.tick) == s.pos {
            s.pos = crate::mix::fader_at(before, s.tick);
        }
    }
}

/// All items of a chart with their first and last tick.
pub fn extents(chart: &Chart) -> impl Iterator<Item = (Item, Tick, Tick)> {
    let phrases = Phrase::ALL
        .into_iter()
        .flat_map(|p| p.of(chart).into_iter().map(move |s| (Item::Phrase(p, s.tick), s.tick, s.tick + s.len)));
    let fades = chart.fader.iter().map(|f| (Item::Fade(f.tick), f.tick, f.tick));
    let spikes = chart.spikes.iter().map(|s| (Item::Spike(s.tick), s.tick, s.tick));
    chart.notes.iter().map(|n| (item(n), n.tick, n.tick + n.kind.len())).chain(fades).chain(spikes).chain(phrases)
}

pub fn everything(chart: &Chart) -> Vec<Item> {
    extents(chart).map(|e| e.0).collect()
}

/// A chart with only the given items.
pub fn part(chart: &Chart, items: &[Item]) -> Chart {
    let chosen: HashSet<Item> = items.iter().copied().collect();
    let mut part = Chart {
        notes: chart.notes.iter().filter(|n| chosen.contains(&item(n))).copied().collect(),
        fader: chart.fader.iter().filter(|f| chosen.contains(&Item::Fade(f.tick))).copied().collect(),
        spikes: chart.spikes.iter().filter(|s| chosen.contains(&Item::Spike(s.tick))).copied().collect(),
        euphoria: chart.euphoria.clone(),
        effects: chart.effects.clone(),
        free_fader: chart.free_fader.clone(),
        ..Default::default()
    };
    for p in Phrase::ALL {
        p.retain(&mut part, |s| chosen.contains(&Item::Phrase(p, s.tick)));
    }
    part
}

/// First and last tick of an item, if the chart has it.
pub fn extent(chart: &Chart, i: Item) -> Option<(Tick, Tick)> {
    extents(chart).find(|e| e.0 == i).map(|e| (e.1, e.2))
}

/// Filters out items the chart does not have.
pub fn existing(chart: &Chart, items: impl IntoIterator<Item = Item>) -> Vec<Item> {
    let all: HashSet<Item> = everything(chart).into_iter().collect();
    items.into_iter().filter(|i| all.contains(i)).collect()
}

/// An edit, as one function per kind of item.
struct Change<N, F, S> {
    note: N,
    /// For spikes too.
    fade: F,
    span: S,
}

impl<N: Fn(Note) -> Note, F: Fn(FaderChange) -> FaderChange, S: Fn(Span) -> Span> Change<N, F, S> {
    fn apply(&self, chart: &Chart, items: &[Item]) -> Result<Edit, Refused> {
        let chosen: HashSet<Item> = items.iter().copied().collect();
        // Old to new position of every edited item.
        let mut now: HashMap<Item, Item> = HashMap::new();
        let mut next = chart.clone();
        for n in next.notes.iter_mut().filter(|n| chosen.contains(&item(n))) {
            let was = item(n);
            *n = (self.note)(*n);
            now.insert(was, item(n));
        }
        let (mut moved, mut stay): (Vec<_>, Vec<_>) =
            next.fader.iter().copied().partition(|f| chosen.contains(&Item::Fade(f.tick)));
        for f in &mut moved {
            let was = Item::Fade(f.tick);
            *f = (self.fade)(*f);
            now.insert(was, Item::Fade(f.tick));
        }
        // A crossfade moved onto another one replaces it.
        stay.retain(|f| moved.iter().all(|m| m.tick != f.tick));
        next.fader = [stay, moved].concat();
        next.fader.sort_by_key(|f| f.tick);
        turn_spikes(&chart.fader, &mut next);
        let (mut moved, mut stay): (Vec<_>, Vec<_>) =
            next.spikes.iter().copied().partition(|s| chosen.contains(&Item::Spike(s.tick)));
        for s in &mut moved {
            let was = *s;
            let to = |pos| (self.fade)(FaderChange { tick: was.tick, pos });
            let there = to(was.pos);
            (s.tick, s.pos) = (there.tick, there.pos);
            // Somewhere else the crossfader may be on the other side.
            if fader_at(&next, s.tick) == s.pos {
                s.pos = to(fader_at(chart, was.tick)).pos;
            }
            now.insert(Item::Spike(was.tick), Item::Spike(s.tick));
        }
        stay.retain(|s| moved.iter().all(|m| m.tick != s.tick));
        next.spikes = [stay, moved].concat();
        for p in Phrase::ALL {
            for s in p.of_mut(&mut next) {
                let was = Item::Phrase(p, s.tick);
                if chosen.contains(&was) {
                    *s = (self.span)(*s);
                    now.insert(was, Item::Phrase(p, s.tick));
                }
            }
        }
        next.normalize();
        let items = existing(&next, items.iter().filter_map(|i| now.get(i).copied()));
        match added_mistake(chart, &next, &now) {
            Some(why) => Err(Refused { why, tried: part(&next, &items) }),
            None => Ok(Edit { chart: next, items }),
        }
    }
}

/// The first rule that the edited items break and did not break before. `now` maps old to new positions.
///
/// Notes silenced by a moved crossfade do not count, since the crossfade has to be moved before its notes can follow.
fn added_mistake(before: &Chart, after: &Chart, now: &HashMap<Item, Item>) -> Option<Mistake> {
    let changed: HashSet<Item> = now.values().copied().collect();
    // Two notes in one place have the same `Item`, so the comparison below could not tell them apart.
    if before.notes.iter().map(item).any(|i| !now.contains_key(&i) && changed.contains(&i)) {
        return Some(Mistake::Overlap);
    }
    if after.spikes.iter().any(|s| {
        let with = Item::Fade(s.tick);
        after.fader.iter().any(|f| f.tick == s.tick) && [Item::Spike(s.tick), with].iter().any(|i| changed.contains(i))
    }) {
        return Some(Mistake::Crossed);
    }
    let outside = |tick: Tick, len: Tick| tick < 0 || tick.saturating_add(len) > MAX_TICK;
    if after.moves().any(|t| outside(t, 0))
        || Phrase::ALL.iter().any(|p| p.of(after).iter().any(|s| outside(s.tick, s.len)))
    {
        return Some(Mistake::Outside);
    }
    for p in Phrase::ALL {
        let mine = |s: &Span| changed.contains(&Item::Phrase(p, s.tick));
        if p.of(after).windows(2).any(|w| w[1].tick < w[0].tick + w[0].len && (mine(&w[0]) || mine(&w[1]))) {
            return Some(Mistake::PhraseOverlap);
        }
    }
    let follow = |i: Item| now.get(&i).copied().unwrap_or(i);
    let known: HashSet<Broken> =
        mistakes(before).into_iter().map(|b| Broken { item: follow(b.item), with: b.with.map(follow), ..b }).collect();
    let is_known = |b: &Broken| {
        known.contains(b) || b.with.is_some_and(|w| known.contains(&Broken { item: w, with: Some(b.item), ..*b }))
    };
    let mine = |b: &Broken| changed.contains(&b.item) || b.with.is_some_and(|w| changed.contains(&w));
    mistakes(after).iter().find(|b| mine(b) && !is_known(b)).map(|b| b.mistake)
}

/// Moves items in time and notes across lanes. The lane shift is limited so that all of them stay in range.
pub fn shift(chart: &Chart, items: &[Item], by: Tick, lanes: i32) -> Result<Edit, Refused> {
    let used =
        || items.iter().filter_map(|i| if let Item::Note(_, lane) = i { Some(lane.index() as i32) } else { None });
    let lanes = lanes.max(-used().min().unwrap_or(0)).min(2 - used().max().unwrap_or(2));
    Change {
        note: |n: Note| Note {
            tick: n.tick.saturating_add(by),
            lane: Lane::ALL[(n.lane.index() as i32 + lanes).clamp(0, 2) as usize],
            ..n
        },
        fade: |f: FaderChange| FaderChange { tick: f.tick.saturating_add(by), ..f },
        span: |s: Span| Span { tick: s.tick.saturating_add(by), ..s },
    }
    .apply(chart, items)
}

/// Swaps green and blue, and left and right on the crossfader.
pub fn mirror(chart: &Chart, items: &[Item]) -> Result<Edit, Refused> {
    let lane = |l: Lane| Lane::ALL[2 - l.index()];
    let pos = |p: FaderPos| match p {
        FaderPos::Left => FaderPos::Right,
        FaderPos::Center => FaderPos::Center,
        FaderPos::Right => FaderPos::Left,
    };
    Change {
        note: |n: Note| Note { lane: lane(n.lane), ..n },
        fade: |f: FaderChange| FaderChange { pos: pos(f.pos), ..f },
        span: |s| s,
    }
    .apply(chart, items)
}

/// Moves the end of a note, or either end of a phrase. Scratches keep whole strokes and euphoria phrases keep whole
/// notes. Taps are unchanged.
pub fn resize(chart: &Chart, i: Item, start: bool, to: Tick) -> Result<Edit, Refused> {
    let note = |n: Note| {
        let len = to.saturating_sub(n.tick).max(1);
        let kind = match n.kind {
            NoteKind::Tap => NoteKind::Tap,
            NoteKind::Hold { .. } => NoteKind::Hold { len },
            NoteKind::FreeScratch { .. } => NoteKind::FreeScratch { len },
            NoteKind::Freestyle { .. } => NoteKind::Freestyle { len },
            NoteKind::SlowScratch { dir, .. } => NoteKind::SlowScratch { len, dir },
            NoteKind::Scratch { step, dir, .. } => NoteKind::Scratch { len: strokes(len, step) * step, step, dir },
        };
        Note { kind, ..n }
    };
    let span = |s: Span| {
        let end = s.tick + s.len;
        let s = if start {
            Span { tick: to.min(end - 1), len: end - to.min(end - 1) }
        } else {
            Span { len: (to - s.tick).max(1), ..s }
        };
        if matches!(i, Item::Phrase(Phrase::Euphoria, _)) { around_notes(chart, s) } else { s }
    };
    Change { note, fade: |f| f, span }.apply(chart, &[i])
}

/// Number of strokes in a scratch of a given length, at least one.
fn strokes(len: Tick, step: Tick) -> Tick {
    ((len + step / 2) / step.max(1)).max(1)
}

/// How the platter moves during a scratch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// A stroke every so many ticks.
    Every(Tick),
    /// One slow stroke that lasts until the end. It always has a direction.
    Long,
}

/// Direction and stroke of a scratch that is judged.
pub fn style(kind: NoteKind) -> Option<(ScratchDir, Stroke)> {
    match kind {
        NoteKind::Scratch { step, dir, .. } => Some((dir, Stroke::Every(step))),
        NoteKind::SlowScratch { dir, .. } => Some((dir, Stroke::Long)),
        _ => None,
    }
}

/// Changes direction or strokes of the scratches among the items.
pub fn restyle(
    chart: &Chart,
    items: &[Item],
    dir: Option<ScratchDir>,
    stroke: Option<Stroke>,
) -> Result<Edit, Refused> {
    let note = |n: Note| {
        let Some((old_dir, old)) = style(n.kind) else { return n };
        let len = n.kind.len();
        let kind = match (dir.unwrap_or(old_dir), stroke.unwrap_or(old)) {
            // Asked for no direction, so it cannot stay long.
            (ScratchDir::Any, Stroke::Long) if dir.is_some() => {
                NoteKind::Scratch { len: strokes(len, PPQ / 2) * (PPQ / 2), step: PPQ / 2, dir: ScratchDir::Any }
            }
            (ScratchDir::Any, Stroke::Long) => NoteKind::SlowScratch { len, dir: ScratchDir::Up },
            (dir, Stroke::Long) => NoteKind::SlowScratch { len, dir },
            (dir, Stroke::Every(step)) if stroke.is_some() => {
                NoteKind::Scratch { len: strokes(len, step) * step, step, dir }
            }
            (dir, Stroke::Every(step)) => NoteKind::Scratch { len, step, dir },
        };
        Note { kind, ..n }
    };
    Change { note, fade: |f| f, span: |s| s }.apply(chart, items)
}

/// Moves the crossfader at a tick, until its next move or until `until`.
pub fn fade(chart: &Chart, at: Tick, until: Option<Tick>, pos: FaderPos) -> Edit {
    let mut next = chart.clone();
    let back = until.map(|t| FaderChange { tick: t, pos: fader_at(chart, t) });
    next.fader.retain(|f| f.tick != at && until.is_none_or(|t| f.tick < at || f.tick > t));
    next.fader.push(FaderChange { tick: at, pos });
    next.fader.extend(back);
    next.fader.sort_by_key(|f| f.tick);
    next.spikes.retain(|s| s.tick != at && Some(s.tick) != until);
    turn_spikes(&chart.fader, &mut next);
    next.normalize();
    let items = existing(&next, [Some(at), until].into_iter().flatten().map(Item::Fade));
    Edit { chart: next, items }
}

/// Flicks the crossfader over and straight back at each of the ticks.
pub fn spikes(chart: &Chart, ticks: &[Tick], pos: FaderPos) -> Result<Edit, Refused> {
    let mut next = chart.clone();
    let mut why = Mistake::There;
    let mut items = vec![];
    for &tick in ticks {
        if !(0..=MAX_TICK).contains(&tick) {
            why = Mistake::Outside;
        } else if chart.fader.iter().any(|f| f.tick == tick) {
            why = Mistake::Crossed;
        } else if fader_at(chart, tick) != pos {
            next.spikes.retain(|s| s.tick != tick);
            next.spikes.push(Spike { tick, pos, len: 0 });
            items.push(Item::Spike(tick));
        }
    }
    if items.is_empty() {
        let tried = ticks.iter().map(|&tick| Spike { tick, pos, len: 0 }).collect();
        return Err(Refused { why, tried: Chart { spikes: tried, ..Default::default() } });
    }
    next.normalize();
    Ok(Edit { chart: next, items })
}

/// Number of notes that are silent after a change of the crossfader but were not before.
pub fn newly_silent(before: &Chart, after: &Chart) -> usize {
    after.notes.iter().filter(|n| silent(after, n) && !silent(before, n)).count()
}

/// Extends a span until no note crosses its ends.
pub fn around_notes(chart: &Chart, mut span: Span) -> Span {
    loop {
        let to = span.tick + span.len;
        let crossing = |at: Tick| chart.notes.iter().filter(move |n| n.tick < at && end(n) > at);
        let start = crossing(span.tick).map(|n| n.tick).min().unwrap_or(span.tick);
        let end = crossing(to).map(end).max().unwrap_or(to);
        if (start, end) == (span.tick, to) {
            return span;
        }
        span = Span { tick: start, len: end - start };
    }
}

pub fn notes_in(chart: &Chart, span: Span) -> usize {
    chart.notes.iter().filter(|n| (span.tick..span.tick + span.len).contains(&n.tick)).count()
}

pub fn mark_euphoria(chart: &Chart, span: Span) -> Result<Edit, Refused> {
    mark(chart, Phrase::Euphoria, span, |c| c.euphoria.push(span))
}

pub fn mark_effect(chart: &Chart, zone: EffectZone) -> Result<Edit, Refused> {
    mark(chart, Phrase::Effects, zone.span, |c| c.effects.push(zone))
}

/// An authored indicator takes precedence over stem analysis for this section.
pub fn mark_cue(chart: &Chart, lane: Lane, span: Span) -> Result<Edit, Refused> {
    match lane {
        Lane::Green => mark(chart, Phrase::GreenCue, span, |c| c.mix_green.push(span)),
        Lane::Blue => mark(chart, Phrase::BlueCue, span, |c| c.mix_blue.push(span)),
        Lane::Red => Err(Refused { why: Mistake::Mixed, tried: Chart::default() }),
    }
}

/// Frees the crossfader. Its moves inside become suggestions.
pub fn mark_mixing(chart: &Chart, span: Span) -> Result<Edit, Refused> {
    let tried = Chart { free_fader: vec![span], ..Default::default() };
    if chart.notes.iter().any(|n| mixed(&tried, n).is_some()) {
        return Err(Refused { why: Mistake::Mixed, tried });
    }
    mark(chart, Phrase::Mixing, span, |c| c.free_fader.push(span))
}

/// Changes effect or lane of the effect zones among the items.
pub fn retune(chart: &Chart, items: &[Item], effect: Option<Effect>, lane: Option<Option<Lane>>) -> Chart {
    let mut next = chart.clone();
    for e in next.effects.iter_mut().filter(|e| items.contains(&Item::Phrase(Phrase::Effects, e.span.tick))) {
        (e.effect, e.lane) = (effect.unwrap_or(e.effect), lane.unwrap_or(e.lane));
    }
    next
}

fn mark(chart: &Chart, phrase: Phrase, span: Span, add: impl Fn(&mut Chart)) -> Result<Edit, Refused> {
    let refuse = |why| {
        let mut tried = Chart::default();
        add(&mut tried);
        Err(Refused { why, tried })
    };
    if span.tick < 0 || span.len <= 0 || span.tick.saturating_add(span.len) > MAX_TICK {
        return refuse(Mistake::Outside);
    }
    if phrase.of(chart).iter().any(|s| s.tick < span.tick + span.len && span.tick < s.tick + s.len) {
        return refuse(Mistake::PhraseOverlap);
    }
    let mut chart = chart.clone();
    add(&mut chart);
    chart.normalize();
    Ok(Edit { chart, items: vec![Item::Phrase(phrase, span.tick)] })
}

/// Copied items, in ticks from the start of the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    part: Chart,
    len: Tick,
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Distance to a second copy that keeps the rhythm: the next step, beat, half bar or bar after its end.
    pub fn period(&self, step: Tick) -> Tick {
        let bar = 4 * PPQ;
        [step, PPQ, 2 * PPQ].into_iter().find(|&p| p >= self.len).unwrap_or((self.len + bar - 1) / bar * bar)
    }
}

/// Also returns the tick of the first item.
pub fn copy(chart: &Chart, items: &[Item]) -> Option<(Clip, Tick)> {
    let extents: Vec<_> = items.iter().filter_map(|&i| extent(chart, i)).collect();
    let from = extents.iter().map(|e| e.0).min()?;
    let to = extents.iter().map(|e| e.1.max(e.0 + 1)).max()?;
    let mut part = part(chart, items);
    part.notes.iter_mut().for_each(|n| n.tick -= from);
    part.fader.iter_mut().for_each(|f| f.tick -= from);
    part.spikes.iter_mut().for_each(|s| s.tick -= from);
    Phrase::ALL.iter().for_each(|p| p.of_mut(&mut part).into_iter().for_each(|s| s.tick -= from));
    Some((Clip { part, len: to - from }, from))
}

/// Adds what fits. Also returns how many items did not, and the reason for the first.
pub fn paste(chart: &Chart, clip: &Clip, at: Tick) -> (Edit, Option<(usize, Mistake)>) {
    let mut next = chart.clone();
    let mut items = vec![];
    // Crossfades first, as they decide which lanes are audible.
    for f in &clip.part.fader {
        let tick = f.tick + at;
        next.fader.retain(|o| o.tick != tick);
        next.spikes.retain(|s| s.tick != tick);
        next.fader.push(FaderChange { tick, ..*f });
        items.push(Item::Fade(tick));
    }
    next.fader.sort_by_key(|f| f.tick);
    turn_spikes(&chart.fader, &mut next);
    next.normalize();
    let mut refused: Option<(usize, Mistake)> = None;
    let later = |s: Span| Span { tick: s.tick + at, ..s };
    let mut take = |next: &mut Chart, marked: Result<Edit, Refused>| match marked {
        Ok(e) => {
            *next = e.chart;
            items.extend(e.items);
        }
        Err(e) => refused = Some(refused.map_or((1, e.why), |(n, first)| (n + 1, first))),
    };
    for s in &clip.part.spikes {
        let marked = spikes(&next, &[s.tick + at], s.pos);
        take(&mut next, marked);
    }
    for &s in &clip.part.euphoria {
        let marked = mark_euphoria(&next, later(s));
        take(&mut next, marked);
    }
    for &e in &clip.part.effects {
        let marked = mark_effect(&next, EffectZone { span: later(e.span), ..e });
        take(&mut next, marked);
    }
    for (lane, spans) in [(Lane::Green, &clip.part.mix_green), (Lane::Blue, &clip.part.mix_blue)] {
        for &s in spans {
            let marked = mark_cue(&next, lane, later(s));
            take(&mut next, marked);
        }
    }
    for &s in &clip.part.free_fader {
        let marked = mark_mixing(&next, later(s));
        take(&mut next, marked);
    }
    let notes: Vec<Note> = clip.part.notes.iter().map(|n| Note { tick: n.tick + at, ..*n }).collect();
    let (placed, late) = place_all(&next, &notes);
    items.extend(placed.items);
    let refused = match (refused, late) {
        (Some((a, why)), Some((b, _))) => Some((a + b, why)),
        (a, b) => a.or(b),
    };
    (Edit { items: existing(&placed.chart, items), chart: placed.chart }, refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tap;
    use Lane::*;

    fn why<T>(r: Result<T, Refused>) -> Option<Mistake> {
        r.err().map(|r| r.why)
    }
    fn hold(tick: Tick, lane: Lane, len: Tick) -> Note {
        Note { tick, lane, kind: NoteKind::Hold { len } }
    }
    fn scratch(tick: Tick, lane: Lane, len: Tick) -> Note {
        Note { tick, lane, kind: NoteKind::Scratch { len, step: 240, dir: ScratchDir::Any } }
    }
    fn of(notes: &[Note]) -> Chart {
        Chart { notes: notes.to_vec(), ..Default::default() }
    }
    fn faded(notes: &[Note], fader: &[(Tick, FaderPos)]) -> Chart {
        Chart { fader: fader.iter().map(|&(tick, pos)| FaderChange { tick, pos }).collect(), ..of(notes) }
    }
    fn fades(c: &Chart) -> Vec<(Tick, FaderPos)> {
        c.fader.iter().map(|f| (f.tick, f.pos)).collect()
    }

    #[test]
    fn notes_go_where_the_rules_allow() {
        let c = of(&[tap(0, Green), scratch(960, Green, 960)]);
        for (n, want) in [
            (tap(0, Red), Ok(())),
            (tap(0, Green), Err(Mistake::Overlap)),
            (tap(1200, Red), Ok(())),
            (tap(1200, Blue), Err(Mistake::Busy)),
            (hold(480, Blue, 480), Ok(())),
            (hold(480, Blue, 481), Err(Mistake::Busy)),
            (hold(1200, Red, 240), Err(Mistake::Busy)),
            (tap(1920, Blue), Ok(())),
            (tap(1920, Green), Ok(())),
            (scratch(1800, Blue, 240), Err(Mistake::Busy)),
            (scratch(4800, Red, 240), Err(Mistake::RedScratch)),
            (Note { tick: 4800, lane: Red, kind: NoteKind::FreeScratch { len: 480 } }, Err(Mistake::RedScratch)),
            (Note { tick: 960, lane: Red, kind: NoteKind::Freestyle { len: 960 } }, Ok(())),
            (Note { tick: 4800, lane: Green, kind: NoteKind::Freestyle { len: 480 } }, Err(Mistake::NoSample)),
            (tap(-1, Red), Err(Mistake::Outside)),
            (hold(MAX_TICK - 5, Red, 100), Err(Mistake::Outside)),
        ] {
            assert_eq!(fits(&c, &n), want, "{n:?}");
            assert_eq!(why(place(&c, n)), want.err());
        }
    }

    #[test]
    fn silent_lanes_take_no_notes() {
        let c = faded(&[], &[(480, FaderPos::Left), (960, FaderPos::Center)]);
        let refused = Err(Mistake::Silent);
        for (n, want) in [
            (tap(479, Blue), Ok(())),
            (tap(480, Blue), refused),
            (tap(480, Green), Ok(())),
            (tap(480, Red), Ok(())),
            (tap(960, Blue), Ok(())),
            (hold(0, Blue, 481), refused),
            (hold(0, Blue, 480), Ok(())),
        ] {
            assert_eq!(fits(&c, &n), want, "{n:?}");
        }
    }

    #[test]
    fn filling_skips_what_is_taken() {
        let c = of(&[tap(480, Green)]);
        let (e, refused) = place_all(&c, &[tap(0, Green), tap(480, Green), tap(960, Green)]);
        assert_eq!(e.chart, of(&[tap(0, Green), tap(480, Green), tap(960, Green)]));
        assert_eq!(e.items.len(), 2);
        assert_eq!(refused, Some((1, Mistake::Overlap)));
    }

    #[test]
    fn moving_keeps_shapes_and_order() {
        let c = of(&[tap(0, Green), tap(480, Red), hold(960, Blue, 480)]);
        let e = shift(&c, &[Item::Note(0, Green), Item::Note(480, Red)], 1440, 0).unwrap();
        assert_eq!(e.chart, of(&[hold(960, Blue, 480), tap(1440, Green), tap(1920, Red)]));
        assert_eq!(e.items, [Item::Note(1440, Green), Item::Note(1920, Red)]);
        // Both move one lane although two were asked for.
        let e = shift(&c, &[Item::Note(0, Green), Item::Note(480, Red)], 0, 2).unwrap();
        assert_eq!(e.items, [Item::Note(0, Red), Item::Note(480, Blue)]);
        assert_eq!(why(shift(&c, &[Item::Note(480, Red)], 600, 1)), Some(Mistake::Overlap));
        assert_eq!(why(shift(&c, &[Item::Note(480, Red)], -481, 0)), Some(Mistake::Outside));
        assert_eq!(
            shift(&c, &[Item::Note(480, Red)], 600, 1).unwrap_err().tried,
            of(&[tap(1080, Blue)]),
            "shows what was tried"
        );
        let c = of(&[scratch(0, Green, 480), tap(960, Red)]);
        assert_eq!(why(shift(&c, &[Item::Note(0, Green)], 0, 1)), Some(Mistake::RedScratch));
        assert!(shift(&c, &[Item::Note(0, Green)], 0, 2).is_ok());
    }

    #[test]
    fn old_mistakes_do_not_stand_in_the_way() {
        // An invalid scratch on red that overlaps a tap.
        let c = of(&[scratch(0, Red, 960), tap(480, Red), tap(1920, Blue)]);
        let both = [Item::Note(0, Red), Item::Note(480, Red)];
        assert_eq!(shift(&c, &both, 2400, 0).unwrap().items, [Item::Note(2400, Red), Item::Note(2880, Red)]);
        assert!(shift(&c, &[Item::Note(1920, Blue)], 480, 0).is_ok());
        assert_eq!(
            why(shift(&c, &[Item::Note(1920, Blue)], -1440, -1)),
            Some(Mistake::Overlap),
            "a new mistake is still refused"
        );
        assert!(shift(&c, &both[..1], 0, -1).is_ok(), "mending is allowed");
    }

    #[test]
    fn fades_move_with_their_notes() {
        let c = faded(&[tap(480, Green), tap(2400, Blue)], &[(480, FaderPos::Left), (960, FaderPos::Center)]);
        let e = shift(&c, &[Item::Fade(480), Item::Fade(960), Item::Note(480, Green)], 1680, 0).unwrap();
        assert_eq!(fades(&e.chart), [(2160, FaderPos::Left), (2640, FaderPos::Center)]);
        assert_eq!(newly_silent(&c, &e.chart), 1);
        // Moving onto another crossfade replaces it, and redundant ones are dropped.
        let e = shift(&c, &[Item::Fade(480)], 480, 0).unwrap();
        assert_eq!(fades(&e.chart), [(960, FaderPos::Left)]);
        assert_eq!(why(shift(&c, &[Item::Note(2400, Blue)], -1800, 0)), Some(Mistake::Silent));
    }

    #[test]
    fn mirroring_swaps_the_outer_lanes() {
        let c = faded(&[tap(0, Green), tap(480, Red), tap(960, Green)], &[(960, FaderPos::Left)]);
        let e = mirror(&c, &everything(&c)).unwrap();
        assert_eq!(e.chart, faded(&[tap(0, Blue), tap(480, Red), tap(960, Blue)], &[(960, FaderPos::Right)]));
        assert_eq!(mirror(&e.chart, &e.items).unwrap().chart, c);
        assert_eq!(why(mirror(&c, &[Item::Note(960, Green)])), Some(Mistake::Silent), "without its fade");
    }

    #[test]
    fn ends_can_be_dragged() {
        let c = Chart {
            euphoria: vec![Span { tick: 0, len: 960 }, Span { tick: 1920, len: 960 }],
            ..of(&[hold(0, Green, 480), tap(960, Green), scratch(960, Blue, 480)])
        };
        assert!(resize(&c, Item::Note(0, Green), false, 1000).is_err());
        assert_eq!(resize(&c, Item::Note(0, Green), false, 960).unwrap().chart.notes[0], hold(0, Green, 960));
        assert_eq!(resize(&c, Item::Note(0, Green), false, -100).unwrap().chart.notes[0], hold(0, Green, 1));
        assert_eq!(resize(&c, Item::Note(960, Blue), false, 1700).unwrap().chart.notes[2], scratch(960, Blue, 720));
        let e = resize(&c, Item::Phrase(Phrase::Euphoria, 1920), true, 960).unwrap();
        assert_eq!(
            (e.chart.euphoria[1], &e.items[..]),
            (Span { tick: 960, len: 1920 }, &[Item::Phrase(Phrase::Euphoria, 960)][..])
        );
        assert_eq!(why(resize(&c, Item::Phrase(Phrase::Euphoria, 0), false, 2000)), Some(Mistake::PhraseOverlap));
    }

    #[test]
    fn scratches_change_style() {
        let c = of(&[tap(0, Green), scratch(960, Blue, 960)]);
        let kind = |dir, step| restyle(&c, &everything(&c), dir, step).unwrap().chart.notes[1].kind;
        assert_eq!(kind(Some(ScratchDir::Up), None), NoteKind::Scratch { len: 960, step: 240, dir: ScratchDir::Up });
        assert_eq!(
            kind(None, Some(Stroke::Every(120))),
            NoteKind::Scratch { len: 960, step: 120, dir: ScratchDir::Any }
        );
        assert_eq!(
            kind(None, Some(Stroke::Every(640))),
            NoteKind::Scratch { len: 1280, step: 640, dir: ScratchDir::Any }
        );
    }

    #[test]
    fn the_fader_moves_and_spikes() {
        use FaderPos::*;
        let c = faded(&[tap(600, Blue)], &[(960, Right), (1920, Center)]);
        let e = fade(&c, 480, None, Left);
        assert_eq!(fades(&e.chart), [(480, Left), (960, Right), (1920, Center)]);
        assert_eq!(newly_silent(&c, &e.chart), 1);
        assert_eq!(
            fades(&fade(&c, 480, Some(720), Left).chart),
            [(480, Left), (720, Center), (960, Right), (1920, Center)]
        );
        // Across another move, it returns to the position the fader has by then.
        assert_eq!(fades(&fade(&c, 480, Some(1200), Left).chart), [(480, Left), (1200, Right), (1920, Center)]);
        assert_eq!(fades(&fade(&c, 960, None, Left).chart), [(960, Left), (1920, Center)]);
        // No change if it is already there.
        assert_eq!(fade(&c, 480, None, Center), Edit { chart: c.clone(), items: vec![] });
        assert_eq!(fades(&remove(&c, &[Item::Fade(960)])), []);
    }

    fn zone(span: Span) -> EffectZone {
        EffectZone { span, ..Default::default() }
    }

    #[test]
    fn phrases_hold_whole_notes() {
        let c = of(&[hold(0, Green, 960), tap(1440, Red), hold(1800, Blue, 480), hold(2160, Red, 480)]);
        let s = around_notes(&c, Span { tick: 480, len: 1440 });
        assert_eq!(s, Span { tick: 0, len: 2640 });
        assert_eq!(notes_in(&c, s), 4);
        let e = mark_euphoria(&c, s).unwrap();
        assert_eq!(why(mark_euphoria(&e.chart, Span { tick: 2639, len: 480 })), Some(Mistake::PhraseOverlap));
        assert!(
            mark_effect(&e.chart, zone(s)).is_ok() && mark_euphoria(&e.chart, Span { tick: 2640, len: 480 }).is_ok()
        );
        assert_eq!(why(mark_effect(&c, zone(Span { tick: -480, len: 960 }))), Some(Mistake::Outside));
    }

    #[test]
    fn copies_carry_everything() {
        let c = Chart {
            effects: vec![EffectZone {
                effect: Effect::Delay,
                lane: Some(Green),
                ..zone(Span { tick: 480, len: 480 })
            }],
            ..faded(&[tap(480, Green), hold(720, Green, 240)], &[(480, FaderPos::Left), (960, FaderPos::Center)])
        };
        let (clip, from) = copy(&c, &everything(&c)).unwrap();
        assert_eq!((from, clip.period(120)), (480, 960));
        let (e, refused) = paste(&c, &clip, 1440);
        assert_eq!(refused, None);
        assert_eq!(e.items.len(), 5);
        assert_eq!(
            fades(&e.chart),
            [(480, FaderPos::Left), (960, FaderPos::Center), (1440, FaderPos::Left), (1920, FaderPos::Center)]
        );
        assert_eq!(e.chart.notes[2..], [tap(1440, Green), hold(1680, Green, 240)]);
        assert_eq!(
            e.chart.effects[1],
            EffectZone { effect: Effect::Delay, lane: Some(Green), ..zone(Span { tick: 1440, len: 480 }) }
        );
        let r = retune(&e.chart, &[Item::Phrase(Phrase::Effects, 1440)], Some(Effect::Wah), Some(None));
        assert_eq!(
            (r.effects[0], r.effects[1]),
            (e.chart.effects[0], EffectZone { effect: Effect::Wah, ..zone(Span { tick: 1440, len: 480 }) })
        );
        // Pasted onto itself, only the crossfades fit.
        let (e, refused) = paste(&c, &clip, 480);
        assert_eq!((e.chart, refused), (c.clone(), Some((3, Mistake::PhraseOverlap))));
        assert!(copy(&c, &[]).is_none() && copy(&c, &[Item::Note(5, Red)]).is_none());
    }

    #[test]
    fn a_copy_follows_in_rhythm() {
        let period = |notes: &[Note]| copy(&of(notes), &everything(&of(notes))).unwrap().0.period(120);
        assert_eq!(period(&[tap(960, Green)]), 120);
        assert_eq!(period(&[tap(960, Green), tap(1080, Green)]), 480);
        assert_eq!(period(&[hold(0, Green, 480)]), 480);
        assert_eq!(period(&[tap(0, Green), tap(1440, Green)]), 1920);
        assert_eq!(period(&[tap(0, Green), tap(1920, Green)]), 3840);
    }

    #[test]
    fn every_result_can_be_played() {
        let c = Chart {
            euphoria: vec![Span { tick: 0, len: 480 }],
            ..faded(&[tap(0, Green), scratch(960, Blue, 960), hold(2400, Red, 480)], &[(960, FaderPos::Right)])
        };
        let all = everything(&c);
        let (clip, _) = copy(&c, &all).unwrap();
        for e in [
            shift(&c, &all, 480, 0).unwrap(),
            paste(&c, &clip, 240).0,
            paste(&c, &clip, 3840).0,
            fade(&c, 240, Some(720), FaderPos::Left),
            resize(&c, Item::Note(960, Blue), false, 1200).unwrap(),
        ] {
            e.chart.check().unwrap();
        }
    }

    fn spiked(fader: &[(Tick, FaderPos)], ticks: &[(Tick, FaderPos)]) -> Chart {
        Chart {
            spikes: ticks.iter().map(|&(tick, pos)| Spike { tick, pos, len: 0 }).collect(),
            ..faded(&[tap(0, Red)], fader)
        }
    }
    fn flicks(c: &Chart) -> Vec<(Tick, FaderPos)> {
        c.spikes.iter().map(|f| (f.tick, f.pos)).collect()
    }

    #[test]
    fn spikes_go_where_the_crossfader_is_not() {
        use FaderPos::*;
        let c = faded(&[], &[(960, Right)]);
        assert_eq!(why(spikes(&c, &[1200], Right)), Some(Mistake::There));
        assert_eq!(why(spikes(&c, &[960], Center)), Some(Mistake::Crossed));
        assert_eq!(why(spikes(&c, &[-5], Left)), Some(Mistake::Outside));
        // Over a longer stretch, those that work.
        let e = spikes(&c, &[720, 960, 1200], Left).unwrap();
        assert_eq!(flicks(&e.chart), [(720, Left), (1200, Left)]);
        assert_eq!(e.items, [Item::Spike(720), Item::Spike(1200)]);
        // A crossfade in the same place replaces the spike.
        assert_eq!(flicks(&fade(&e.chart, 720, None, Left).chart), [(1200, Left)]);
        e.chart.check().unwrap();
    }

    #[test]
    fn a_free_crossfader_is_edited_like_other_phrases() {
        let span = |tick, len| Span { tick, len };
        let c = Chart { notes: vec![tap(0, Green), tap(960, Red), tap(3840, Blue)], ..Default::default() };
        let why = |r: Result<Edit, Refused>| r.err().map(|r| r.why);
        assert_eq!(why(mark_mixing(&c, span(0, 960))), Some(Mistake::Mixed), "over a green note");
        assert_eq!(why(mark_mixing(&c, span(-480, 960))), Some(Mistake::Mixed));
        let e = mark_mixing(&c, span(480, 1920)).unwrap();
        let zone = Item::Phrase(Phrase::Mixing, 480);
        assert_eq!((e.items.clone(), &e.chart.free_fader[..]), (vec![zone], &[span(480, 1920)][..]));
        assert_eq!(why(mark_mixing(&e.chart, span(960, 480))), Some(Mistake::PhraseOverlap));
        assert_eq!(why(place(&e.chart, tap(960, Blue))), Some(Mistake::Mixed));
        assert!(place(&e.chart, tap(1440, Red)).is_ok());
        // Moved and resized, but not over the blue note.
        assert_eq!(shift(&e.chart, &[zone], 480, 0).unwrap().chart.free_fader, [span(960, 1920)]);
        assert_eq!(why(shift(&e.chart, &[zone], 1920, 0)), Some(Mistake::Mixed));
        assert_eq!(why(resize(&e.chart, zone, false, 3900)), Some(Mistake::Mixed));
        assert_eq!(resize(&e.chart, zone, false, 1440).unwrap().chart.free_fader, [span(480, 960)]);
        let (clip, _) = copy(&e.chart, &[zone]).unwrap();
        let (pasted, refused) = paste(&e.chart, &clip, 4800);
        assert_eq!((pasted.chart.free_fader.len(), refused), (2, None));
        assert!(remove(&e.chart, &[zone]).free_fader.is_empty());
    }

    #[test]
    fn spikes_turn_around_when_the_crossfader_moves() {
        use FaderPos::*;
        let c = spiked(&[], &[(480, Right), (960, Left)]);
        let e = fade(&c, 240, None, Right);
        assert_eq!(flicks(&e.chart), [(480, Center), (960, Left)]);
        assert_eq!(flicks(&remove(&e.chart, &[Item::Fade(240)])), [(480, Right), (960, Left)]);
    }

    #[test]
    fn spikes_are_moved_copied_and_mirrored_like_notes() {
        use FaderPos::*;
        let c = spiked(&[(960, Right)], &[(480, Right), (600, Right)]);
        let both = [Item::Spike(480), Item::Spike(600)];
        assert_eq!(flicks(&shift(&c, &both, 120, 0).unwrap().chart), [(600, Right), (720, Right)]);
        // On the other side of the crossfade they lead back to the middle.
        assert_eq!(flicks(&shift(&c, &both, 960, 0).unwrap().chart), [(1440, Center), (1560, Center)]);
        assert_eq!(why(shift(&c, &both, 360, 0)), Some(Mistake::Crossed));
        assert_eq!(flicks(&mirror(&c, &both).unwrap().chart), [(480, Left), (600, Left)]);
        let (clip, from) = copy(&c, &both).unwrap();
        assert_eq!(from, 480);
        assert_eq!(flicks(&paste(&c, &clip, 0).0.chart), [(0, Right), (120, Right), (480, Right), (600, Right)]);
        assert_eq!(paste(&c, &clip, 2000).1, Some((2, Mistake::There)));
        assert!(flicks(&remove(&c, &both)).is_empty());
    }

    #[test]
    fn a_scratch_can_become_one_long_stroke_and_back() {
        let c = of(&[scratch(0, Blue, 960)]);
        let set = |c: &Chart, dir, stroke| restyle(c, &[Item::Note(0, Blue)], dir, stroke).unwrap().chart;
        let long = set(&c, None, Some(Stroke::Long));
        assert_eq!(long.notes[0].kind, NoteKind::SlowScratch { len: 960, dir: ScratchDir::Up });
        long.check().unwrap();
        let down = set(&long, Some(ScratchDir::Down), None);
        assert_eq!(down.notes[0].kind, NoteKind::SlowScratch { len: 960, dir: ScratchDir::Down });
        let back = set(&down, Some(ScratchDir::Any), None);
        assert_eq!(back.notes[0].kind, NoteKind::Scratch { len: 960, step: 240, dir: ScratchDir::Any });
        assert_eq!(resize(&down, Item::Note(0, Blue), false, 700).unwrap().chart.notes[0].kind.len(), 700);
    }
}
