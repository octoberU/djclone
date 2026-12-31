//! Building a move, and what each difficulty plays of it.

use super::board::{Board, Spot};
use super::{LEN, Put, STEP};
use crate::mix::{Part, Route, Voice};
use djc_core::{Chart, Effect, EffectZone, FaderChange, FaderPos, Lane, Note, NoteKind, ScratchDir, Span, Tick};
use std::collections::BTreeMap;

pub const G: Lane = Lane::Green;
pub const R: Lane = Lane::Red;
pub const B: Lane = Lane::Blue;

/// Quieter than this, a note seems to play nothing.
const HEARD: f32 = 0.07;
/// Quieter than this, a song can be cut without anyone noticing.
const SILENT: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Tap,
    Hold,
    Freestyle,
    /// 16ths per stroke.
    Scratch(i32, ScratchDir),
    Fade(FaderPos),
    Spike(FaderPos),
    /// The crossfader is free, and where it might go meanwhile.
    Mixing,
    Hint(FaderPos),
    Effect(Effect),
}

/// Something to do, in 16ths from the start of the section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Todo {
    pub act: Act,
    pub at: i32,
    pub lane: Lane,
    pub len: i32,
}

impl Todo {
    fn new(act: Act, at: i32, lane: Lane, len: i32) -> Self {
        Self { act, at, lane, len }
    }
    fn note(&self) -> bool {
        matches!(self.act, Act::Tap | Act::Hold | Act::Freestyle | Act::Scratch(..))
    }
    fn scratch(&self) -> bool {
        matches!(self.act, Act::Scratch(..))
    }
    fn end(&self) -> i32 {
        self.at + self.len
    }
}

/// The side of the crossfader on which only this song plays.
pub fn side(lane: Lane) -> FaderPos {
    if lane == G { FaderPos::Left } else { FaderPos::Right }
}
fn other(lane: Lane) -> Lane {
    if lane == G { B } else { G }
}
/// The lane that a side of the crossfader silences.
fn cut(pos: FaderPos) -> Option<Lane> {
    [G, B].into_iter().find(|&l| !pos.lane_audible(l))
}
fn route(lane: Lane) -> Route {
    Route::ALL[lane.index()]
}

/// Four bars being made. All positions are 16ths from its start. `lo` and `hi` are the difficulties that play
/// something, 0 to 3.
pub struct Take<'a> {
    pub board: &'a Board,
    pub spot: &'a Spot,
    /// How much happens in the music: 0 quiet, 1 in between, 2 a peak.
    pub e: usize,
    /// How far down its list the sample of each song is taken from.
    taste: [usize; 2],
    pub(super) samples: [bool; 2],
    pub(super) puts: Vec<Put>,
    todo: Vec<(Todo, usize, usize)>,
}

impl<'a> Take<'a> {
    pub fn new(board: &'a Board, spot: &'a Spot, taste: [usize; 2]) -> Self {
        Self { board, spot, e: spot.energy, taste, samples: [false; 2], puts: vec![], todo: vec![] }
    }

    fn voice(&self, lane: Lane, part: Part) -> Voice {
        Voice { song: self.board.songs[(lane == B) as usize], part }
    }
    /// The parts of a song that carry its tune.
    fn tune(&self, lane: Lane) -> [(Voice, f32); 2] {
        let gains = if lane == G { [1.0, 0.85] } else { [0.9, 1.0] };
        [(self.voice(lane, Part::Vocals), gains[0]), (self.voice(lane, Part::Other), gains[1])]
    }

    /// A stem from where it is now.
    fn put(&mut self, lane: Route, (voice, gain): (Voice, f32), at: i32, len: i32) {
        let goes_on = |p: &&mut Put| !p.sample && (p.lane, p.voice, p.gain, p.at + p.len) == (lane, voice, gain, at);
        if let Some(p) = self.puts.iter_mut().find(goes_on) {
            p.len += len;
            return;
        }
        let from = self.spot.at + self.spot.shift[voice.song.min(1)] + at * STEP;
        self.puts.push(Put { voice, lane, at, len, from, gain, sample: false });
    }

    /// Drums and bass, which belong to nobody.
    pub fn beat(&mut self, at: i32, len: i32) {
        for part in [Part::Drums, Part::Bass] {
            self.put(Route::Backing, (Voice { song: self.spot.drums, part }, 1.0), at, len);
        }
    }
    /// A song from where it is now.
    pub fn play(&mut self, lane: Lane, at: i32, len: i32) {
        self.tune(lane).into_iter().for_each(|v| self.put(route(lane), v, at, len));
    }
    pub fn play_part(&mut self, lane: Lane, part: Part, at: i32, len: i32) {
        self.tune(lane).into_iter().filter(|v| v.0.part == part).for_each(|v| self.put(route(lane), v, at, len));
    }

    pub fn add(&mut self, act: Act, at: i32, lane: Lane, len: i32, lo: usize, hi: usize) {
        self.todo.push((Todo::new(act, at, lane, len), lo, hi));
    }
    pub fn tap(&mut self, at: i32, lane: Lane, lo: usize) {
        self.add(Act::Tap, at, lane, 0, lo, 3);
    }
    /// The crossfader goes to a song, with a note where it lands.
    pub fn go(&mut self, at: i32, lane: Lane, lo: usize, note: Option<usize>) {
        self.add(Act::Fade(side(lane)), at, lane, 0, lo, 3);
        if let Some(lo) = note {
            self.tap(at, lane, lo);
        }
    }
    /// The crossfader opens both songs.
    pub fn open(&mut self, at: i32, lo: usize, note: Option<usize>) {
        self.add(Act::Fade(FaderPos::Center), at, G, 0, lo, 3);
        if let Some(lo) = note {
            self.tap(at, G, lo);
        }
    }

    /// Short pieces of either song on the red lane, and the notes that play them. Even numbers are song A. Difficulties
    /// below `lo` hold one note over all of them, as a sample is never heard without a note.
    pub fn shout(&mut self, at: &[i32], len: i32, which: usize, lo: usize) {
        let song = which % 2;
        let Some((voice, from)) = self.board.word(song, which / 2 + self.taste[song]) else { return };
        self.samples[song] = true;
        for &at in at {
            self.puts.push(Put { voice, lane: Route::Red, at, len, from: from * STEP, gain: 1.1, sample: true });
        }
        if let &[first, .., last] = at {
            at.iter().for_each(|&at| self.tap(at, R, lo));
            if lo > 0 {
                self.add(Act::Hold, first, R, last + len - first, 0, lo - 1);
            }
        } else {
            at.iter().for_each(|&at| self.tap(at, R, 0));
        }
    }
    /// The same in a zone where every tap plays it.
    pub fn free(&mut self, at: i32, len: i32, which: usize) {
        let song = which % 2;
        let Some((voice, from)) = self.board.word(song, which / 2 + self.taste[song]) else { return };
        self.samples[song] = true;
        self.puts.push(Put { voice, lane: Route::Red, at, len: 3, from: from * STEP, gain: 1.1, sample: true });
        self.add(Act::Freestyle, at, R, len, 0, 3);
    }
    /// Both songs at once, for the player to choose from. The hints follow the one that sings.
    pub fn mix(&mut self, at: i32, len: i32) {
        self.play(G, at, len);
        self.play(B, at, len);
        self.open(at, 1, None);
        self.add(Act::Mixing, at, G, len, 1, 3);
        let mut before = None;
        for (at, lane) in self.singers(at, len) {
            if before != Some(lane) {
                self.add(Act::Hint(lane.map_or(FaderPos::Center, side)), at, G, 0, 1, 3);
            }
            before = Some(lane);
        }
    }

    /// Which song should be heard alone, for every beat. Both if they sing together.
    fn singers(&self, at: i32, len: i32) -> Vec<(i32, Option<Lane>)> {
        let voice =
            |lane: Lane, k: i32| (k..k + 4).map(|k| self.loud(self.voice(lane, Part::Vocals), k)).sum::<f32>() / 4.0;
        let beats = || (at..at + len).step_by(4);
        let found: Vec<_> = beats()
            .map(|k| {
                let (a, b) = (voice(G, k), voice(B, k));
                let alone = a.max(b) > 0.15 && a.min(b) < a.max(b) * 0.5;
                (k, alone.then_some(if a > b { G } else { B }))
            })
            .collect();
        let turns = found.windows(2).filter(|w| w[0].1 != w[1].1).count();
        let mut out = if turns >= 2 {
            found
        } else {
            // Nobody takes turns here, so they do it by themselves: every two beats, and faster to the end.
            let turn = |i: i32| if i < len / 8 { i / 2 % 2 } else { i % 2 };
            beats().enumerate().map(|(i, k)| (k, Some([G, B][turn(i as i32) as usize]))).collect()
        };
        if self.e == 2 {
            let last = at + len - 4;
            out.retain(|b| b.0 < last);
            out.extend([(last, Some(G)), (last + 2, Some(B))]);
        }
        out
    }

    /// The same for a long one, which is held.
    pub fn held_sample(&mut self, at: i32, len: i32, which: usize) {
        if let Some((voice, from)) = self.board.long(which) {
            self.puts.push(Put { voice, lane: Route::Red, at, len, from: from * STEP, gain: 1.0, sample: true });
        }
        self.add(Act::Hold, at, R, len - 1, 0, 3);
    }

    /// A song under the hand, in any direction. It goes on below, there is nothing else on the lane. `strokes` is what
    /// Expert plays instead.
    pub fn rub(&mut self, lane: Lane, at: i32, len: i32, lo: usize, strokes: &[(i32, i32, ScratchDir)]) {
        self.play(lane, at, len);
        for &(o, n, way) in strokes {
            self.add(Act::Scratch(n, way), at + o, lane, n, 3, 3);
        }
        for level in lo..=if strokes.is_empty() { 3 } else { 2 } {
            // The easier ones get fewer strokes, and no more than two beats.
            let (len, step) = if level > 1 { (len, 1) } else { (len.min(8), 2) };
            self.add(Act::Scratch(step, ScratchDir::Any), at, lane, len, level, level);
        }
    }

    fn here(&self, song: usize) -> i32 {
        (self.spot.at + self.spot.shift[song.min(1)] + STEP / 2).div_euclid(STEP)
    }
    pub fn hit(&self, v: Voice, at: i32) -> f32 {
        let stem = self.board.ear.of(v);
        stem.at(&stem.hit, self.here(v.song) + at)
    }
    fn loud(&self, v: Voice, at: i32) -> f32 {
        let stem = self.board.ear.of(v);
        stem.at(&stem.loud, self.here(v.song) + at)
    }

    /// The song with the clearer beginnings at some places.
    pub fn leader(&self, at: impl Iterator<Item = i32> + Clone) -> (Lane, Lane) {
        let sum = |lane| {
            at.clone().map(|k| self.tune(lane).iter().map(|v| self.hit(v.0, k)).fold(0.0, f32::max)).sum::<f32>()
        };
        if sum(G) >= sum(B) { (G, B) } else { (B, G) }
    }
    /// The number of the section.
    pub fn index(&self) -> usize {
        let first = self.board.spots.first().map_or(0, |s| s.at);
        ((self.spot.at - first) / super::SECTION) as usize
    }
    pub fn opposite(&self, lane: Lane) -> Lane {
        other(lane)
    }

    /// The rhythm that agrees most with what the tune of a song does in its first bar.
    pub fn best<'r>(&self, options: &[&'r [i32]], lane: Lane) -> &'r [i32] {
        let voice = self.voice(lane, Part::Other);
        let fit =
            |o: &[i32]| o.iter().map(|&k| self.hit(voice, k)).sum::<f32>() / o.len() as f32 + 0.02 * o.len() as f32;
        options.iter().copied().reduce(|a, b| if fit(b) > fit(a) { b } else { a }).unwrap_or(&[])
    }

    /// The clearest beginnings of a song in a stretch, at least `gap` apart.
    pub fn hits(&self, lane: Lane, at: i32, len: i32, count: usize, gap: i32) -> Vec<i32> {
        let score = |k: i32| {
            let clear = self.tune(lane).map(|(v, _)| if self.loud(v, k) > 0.15 { self.hit(v, k) } else { 0.0 });
            let weight = if k % 4 == 0 {
                1.15
            } else if k % 2 == 0 {
                1.0
            } else {
                0.7
            };
            clear[0].max(clear[1]) * weight
        };
        let mut all: Vec<(f32, i32)> = (at..at + len).map(|k| (score(k), k)).filter(|s| s.0 > 0.3).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut found: Vec<i32> = vec![];
        for (_, k) in all {
            if found.len() < count && found.iter().all(|f| (f - k).abs() >= gap) {
                found.push(k);
            }
        }
        found.sort();
        found
    }

    /// The loudest thing on a lane in a 16th, compared with the loud parts of its stem.
    fn level_of(&self, lane: Lane, at: i32, start: bool) -> f32 {
        let playing = self.puts.iter().filter(|p| p.lane == route(lane) && (p.at..p.at + p.len).contains(&at));
        playing
            .map(|p| {
                let stem = self.board.ear.of(p.voice);
                let step = (p.from + STEP / 2).div_euclid(STEP) + at - p.at;
                p.gain * stem.at(if start { &stem.start } else { &stem.loud }, step)
            })
            .fold(0.0, f32::max)
    }

    /// Whether a note would play something. A scratch always does, whatever is on the record.
    fn sounds(&self, t: &Todo) -> bool {
        t.scratch() || (t.at..LEN.min(t.at + t.len.clamp(2, 4))).any(|k| self.level_of(t.lane, k, true) > HEARD)
    }

    /// What a difficulty plays, and how much of it was left out because nothing would be heard.
    pub fn level(&self, level: usize) -> (Vec<Todo>, usize) {
        let mine = self.todo.iter().filter(|t| (t.1..=t.2).contains(&level)).map(|t| t.0);
        // On Easy the crossfader stays where it is.
        let mine = mine.filter(|t| level > 0 || !matches!(t.act, Act::Fade(_) | Act::Spike(_)));
        let (all, lost): (Vec<Todo>, Vec<Todo>) = mine.partition(|t| !t.note() || self.sounds(t));
        let mut fades: Vec<(i32, FaderPos)> =
            all.iter().filter_map(|t| if let Act::Fade(pos) = t.act { Some((t.at, pos)) } else { None }).collect();
        fades.sort_by_key(|f| f.0);
        // Leaving out a crossfade must not silence the song that plays by then.
        for i in 0..fades.len() {
            let until = fades.get(i + 1).map_or(LEN, |f| f.0);
            let silences = cut(fades[i].1).is_some_and(|lane| {
                (fades[i].0..until).filter(|&k| self.level_of(lane, k, false) > SILENT).count() > 1
            });
            if silences {
                fades[i].1 = FaderPos::Center;
            }
        }
        (tidy(&all, fades), lost.len())
    }
}

/// Makes the notes follow the rules: nothing on a lane that is cut, nothing at once that needs a third hand, and time to
/// lift the finger.
fn tidy(all: &[Todo], fades: Vec<(i32, FaderPos)>) -> Vec<Todo> {
    let mut fades: BTreeMap<i32, FaderPos> = fades.into_iter().collect();
    fades.entry(0).or_insert(FaderPos::Center);
    let at = |fades: &BTreeMap<i32, FaderPos>, k: i32| fades.range(..=k).next_back().map_or(FaderPos::Center, |f| *f.1);
    let mut notes: Vec<Todo> = all.iter().filter(|t| t.note()).copied().collect();
    notes.sort_by_key(|t| (t.at, t.lane.index()));
    for n in &notes {
        if cut(at(&fades, n.at)) == Some(n.lane) {
            let bar = n.at / 16 * 16;
            let free = !fades.contains_key(&bar) && fades.range(bar + 1..=n.at).next().is_none();
            fades.insert(if free { bar } else { n.at }, FaderPos::Center);
        }
        fades.retain(|&k, pos| !(n.at < k && k < n.end() && cut(*pos) == Some(n.lane)));
    }

    let mut clean: Vec<Todo> = vec![];
    for n in notes {
        let clashes = |m: &Todo| {
            let red = |t: &Todo| t.lane == R && matches!(t.act, Act::Tap | Act::Freestyle);
            n.at < m.at + m.len.max(1) && (m.lane == n.lane || (m.scratch() || n.scratch()) && !red(m) && !red(&n))
        };
        if !clean.iter().any(clashes) {
            clean.push(n);
        }
    }
    for i in 0..clean.len() {
        let n = clean[i];
        if n.act == Act::Hold {
            let next = clean.iter().filter(|m| m.lane == n.lane && m.at > n.at).map(|m| m.at).min();
            let room = next.map_or(n.len, |k| n.len.min(k - n.at - 2));
            clean[i] = if room >= 4 { Todo { len: room, ..n } } else { Todo { act: Act::Tap, len: 0, ..n } };
        }
    }
    let mut i = 0;
    while i < clean.len() {
        let n = clean[i];
        let next = (i + 1..clean.len()).find(|&j| clean[j].lane == n.lane);
        if n.scratch()
            && let Some(j) = next
            && !clean[j].scratch()
            && clean[j].at <= n.end()
        {
            if n.len >= 3 {
                clean[i].len -= 1;
            } else {
                clean.remove(j);
                continue;
            }
        }
        i += 1;
    }

    let mut out = clean;
    out.extend(fades.iter().map(|(&k, &pos)| Todo::new(Act::Fade(pos), k, G, 0)));
    let spikes = all.iter().filter(|t| match t.act {
        Act::Spike(pos) => !fades.contains_key(&t.at) && at(&fades, t.at) != pos,
        _ => false,
    });
    out.extend(spikes);
    out.extend(all.iter().filter(|t| matches!(t.act, Act::Mixing | Act::Hint(_))));
    let mut free = 0;
    for z in all.iter().filter(|t| matches!(t.act, Act::Effect(_))) {
        if z.at >= free {
            free = z.end();
            out.push(*z);
        }
    }
    out
}

/// As a chart, from tick `start`. Leaves out what would go past `end`.
pub fn chart(todo: &[Todo], start: Tick, end: Tick) -> Chart {
    let mut c = Chart::default();
    for t in todo {
        let (tick, mut len) = (start + t.at * STEP, t.len * STEP);
        if tick >= end {
            continue;
        }
        if matches!(t.act, Act::Hold | Act::Freestyle) {
            len = len.min(end - tick);
        }
        let kind = match t.act {
            Act::Tap => NoteKind::Tap,
            Act::Hold | Act::Freestyle if len < 4 * STEP => NoteKind::Tap,
            Act::Freestyle => NoteKind::Freestyle { len },
            // The finger needs a moment to come up.
            Act::Hold => NoteKind::Hold { len: len - STEP / 4 },
            Act::Scratch(step, dir) => NoteKind::Scratch { len, step: (step * STEP).min(len), dir },
            Act::Mixing => {
                c.free_fader.push(Span { tick, len: len.min(end - tick) });
                continue;
            }
            Act::Fade(pos) | Act::Hint(pos) => {
                c.fader.push(FaderChange { tick, pos });
                continue;
            }
            Act::Spike(pos) => {
                c.spikes.push(FaderChange { tick, pos }.into());
                continue;
            }
            Act::Effect(effect) => {
                let span = Span { tick, len: len.min(end - tick) };
                c.effects.push(EffectZone { span, lane: Some(t.lane), effect });
                continue;
            }
        };
        if tick + kind.len() <= end {
            c.notes.push(Note { tick, lane: t.lane, kind });
        }
    }
    c.notes.sort_by_key(|n| (n.tick, n.lane.index()));
    c.fader.sort_by_key(|f| f.tick);
    // A hint replaces the crossfade that opens its zone.
    c.fader.dedup_by(|late, early| {
        let same = late.tick == early.tick;
        if same {
            early.pos = late.pos;
        }
        same
    });
    c.spikes.sort_by_key(|f| f.tick);
    c.effects.sort_by_key(|e| e.span.tick);
    c
}
