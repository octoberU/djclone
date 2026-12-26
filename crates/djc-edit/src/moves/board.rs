//! What the moves know about a mix: where its sections are, what plays there, and which pieces of it make good samples.

use super::list::Move;
use super::take::{Take, chart};
use super::{Ear, LEN, Made, SECTION, STEP, Stem};
use crate::Project;
use crate::mix::{BAR, Clip, Mix, Part, Route, Row, Sound, Voice};
use djc_core::{Difficulty, Tick};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// Samples offered per song.
const WORDS: usize = 12;

/// Four bars of the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub at: Tick,
    /// Earlier than a whole section where the song ends.
    pub end: Tick,
    /// 0 is a quiet part, 1 in between, 2 a peak.
    pub energy: usize,
    /// What to add to a tick to get the place in each song.
    pub(super) shift: [Tick; 2],
    /// The song that gives the drums and the bass.
    pub(super) drums: usize,
    /// How loud what does not belong here may be: less than 1 where one song is over and the other fades out.
    pub(super) fade: f32,
}

pub struct Board {
    pub spots: Vec<Spot>,
    /// How full each bar is, 0 to 1, from the first section on.
    pub energy: Vec<f32>,
    pub(super) ear: Arc<Ear>,
    /// The songs on the green and on the blue lane.
    pub(super) songs: [usize; 2],
    words: [Vec<(Voice, i32)>; 2],
    long: Vec<(Voice, i32)>,
}

/// Ticks a clip has in common with a stretch.
fn shared(c: &Clip, (from, to): (Tick, Tick)) -> Tick {
    (c.end().min(to) - c.at.max(from)).max(0)
}

fn heard(row: &Row, c: &Clip) -> bool {
    !row.mute && !c.mute
}

fn voices(mix: &Mix) -> impl Iterator<Item = (&Row, &Clip, Voice)> {
    let clips = mix.rows.iter().flat_map(|r| r.clips.iter().map(move |c| (r, c)));
    clips.filter_map(|(r, c)| if let Sound::Song(v) = c.sound { Some((r, c, v)) } else { None })
}

/// Which song is on the green lane, and which on the blue one.
fn sides(mix: &Mix) -> [usize; 2] {
    let mut score = 0i64;
    for (row, c, v) in voices(mix) {
        let way = match c.lane.unwrap_or(row.lane) {
            Route::Green => 1,
            Route::Blue => -1,
            _ => 0,
        };
        score += way * c.len as i64 * if v.song == 0 { 1 } else { -1 };
    }
    if score < 0 { [1, 0] } else { [0, 1] }
}

/// How far a song is ahead of the mix around a stretch: what most of its clips there agree on. Samples and scratches
/// play from elsewhere, but they are short.
fn shift(project: &Project, mix: &Mix, song: usize, (from, to): (Tick, Tick)) -> Tick {
    let count = |near: Tick| {
        let mut votes: HashMap<Tick, Tick> = HashMap::new();
        for (_, c, _) in voices(mix).filter(|(_, c, v)| v.song == song && !c.reverse) {
            for at in (c.at..c.end()).step_by(c.span().max(1) as usize) {
                let round = Clip { at, len: c.span().min(c.end() - at), repeat: None, ..c.clone() };
                let weight = shared(&round, (from, to)) * 2 + shared(&round, (from - near, to + near));
                if weight > 0 {
                    *votes.entry(c.from - at).or_default() += weight;
                }
            }
        }
        votes.into_iter().max_by_key(|&(shift, votes)| (votes, -shift.abs(), shift)).map(|v| v.0)
    };
    let mut shift = count(SECTION).or_else(|| count(djc_core::chart::MAX_TICK / 2)).unwrap_or(0);
    // Where the song is over, take something from before, at the same place of a phrase.
    let (first, last) = project.extent(Sound::Song(Voice { song, part: Part::Full }));
    let phrase = if last - first > 8 * SECTION { 4 * SECTION } else { SECTION };
    // The very end of a song may be missing.
    while to + shift > last + BAR && from + shift - phrase >= first.max(0) {
        shift -= phrase;
    }
    while from + shift < first.min(0) {
        shift += phrase;
    }
    shift
}

/// Moments of a stem that work on their own: a clear beginning after a quieter spot, and full for the next `len` 16ths.
fn chops(stem: &Stem, within: Range<i32>, len: i32) -> Vec<(f32, i32)> {
    let mut all: Vec<(f32, i32)> = within
        .map(|k| {
            let loud = |k| stem.at(&stem.loud, k);
            let body = (k..k + len).map(loud).sum::<f32>() / len as f32;
            let fresh = if loud(k - 1) < 0.5 * body { 1.0 } else { 0.45 };
            (stem.at(&stem.hit, k) * body.min(1.2) * fresh, k)
        })
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut found: Vec<(f32, i32)> = vec![];
    for (score, k) in all {
        if score > 0.3 && found.len() < WORDS && found.iter().all(|f| (f.1 - k).abs() >= 2) {
            found.push((score, k));
        }
    }
    found
}

/// The value below which a part of the values lies.
fn percentile(values: &[f32], part: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = part * (sorted.len().max(1) - 1) as f32;
    let value = |i: usize| sorted.get(i).copied().unwrap_or(0.0);
    value(at as usize) + (value(at as usize + 1) - value(at as usize)).max(0.0) * at.fract()
}

impl Board {
    /// `None` unless the mix has two songs. `nudge` moves all sections by some bars.
    pub fn new(project: &Project, ear: Arc<Ear>, nudge: Tick) -> Option<Self> {
        let mix = project.mix.as_ref().filter(|_| project.sources.len() > 1)?;
        let (start, end) = mix.ends();
        let first = (start.max(0) + BAR - 1) / BAR;
        // Whoever cut the start did it at the beginning of a phrase.
        let begin = if mix.start.is_some() { 0 } else { Self::phase(project, mix, &ear, first, end / BAR) };
        let first = (first + (begin + nudge).rem_euclid(4)) * BAR;
        let songs = sides(mix);
        let mut spots: Vec<Spot> = (0..)
            .map(|i| first + i * SECTION)
            .take_while(|at| at + 2 * BAR <= end)
            .map(|at| {
                let near = (at - SECTION, at + 2 * SECTION);
                let drums = [0, 1].map(|song| {
                    let mine = voices(mix).filter(|(r, c, v)| {
                        v.song == song && matches!(v.part, Part::Drums | Part::Full) && heard(r, c)
                    });
                    mine.map(|(_, c, _)| shared(c, near)).sum::<Tick>()
                });
                Spot {
                    at,
                    end: end.min(at + SECTION),
                    energy: 0,
                    shift: [0, 1].map(|song| shift(project, mix, song, (at, at + SECTION))),
                    drums: if drums[songs[0]] > drums[songs[1]] { songs[0] } else { songs[1] },
                    fade: 1.0,
                }
            })
            .collect();
        // Where the songs would be without those that are over.
        let mut own = spots.first().map_or([0; 2], |s| s.shift);
        for s in &mut spots {
            let over = [0, 1].map(|song| {
                let (_, last) = project.extent(Sound::Song(Voice { song, part: Part::Full }));
                let over = s.end + own[song] > last + BAR && s.shift[song] < own[song];
                own[song] = if over { own[song] } else { s.shift[song] };
                over
            });
            if let Some(left) = [0, 1].into_iter().find(|&song| !over[song] && over[1 - song]) {
                let from = (s.at + s.shift[left]).div_euclid(STEP);
                let loud = |stem: &Stem| (from..from + LEN).map(|k| stem.at(&stem.loud, k)).sum::<f32>() / LEN as f32;
                s.fade = ear.0[left].iter().map(loud).fold(0.15, f32::max).min(1.0);
            }
        }
        let energy = energies(&ear, &mut spots);
        let mut board = Self { spots, energy, ear, songs, words: Default::default(), long: vec![] };
        board.find_samples();
        Some(board)
    }

    /// In which of the first four bars the phrases of the music begin: where the most changes.
    fn phase(project: &Project, mix: &Mix, ear: &Ear, first: Tick, last: Tick) -> Tick {
        let shifts = [0, 1].map(|song| shift(project, mix, song, (first * BAR, last * BAR)));
        let bar = |stem: &Stem, song: usize, b: Tick| {
            let from = (b * BAR + shifts[song]).div_euclid(STEP);
            (from..from + 16).map(|k| stem.at(&stem.loud, k)).sum::<f32>() / 16.0
        };
        let mut change = [0.0f32; 4];
        for b in first + 1..last {
            for (song, stems) in ear.0.iter().enumerate() {
                for stem in stems {
                    change[((b - first) % 4) as usize] += (bar(stem, song, b) - bar(stem, song, b - 1)).abs();
                }
            }
        }
        // The first bar unless another one is clearly better.
        (1..4).filter(|&i| change[i] > 1.2 * change[0]).max_by(|&a, &b| change[a].total_cmp(&change[b])).unwrap_or(0)
            as Tick
    }

    fn find_samples(&mut self) {
        let Some((first, last)) = self.spots.first().zip(self.spots.last()) else { return };
        let pick = |song: usize, len: i32| {
            let from = (first.at + first.shift[song]) / STEP - 2 * LEN;
            let to = (last.end + last.shift[song]) / STEP - len;
            // From the voice, or from the other instruments if nobody sings.
            [Part::Vocals, Part::Other]
                .into_iter()
                .map(|part| {
                    let voice = Voice { song, part };
                    let found = chops(self.ear.of(voice), from.min(to)..to, len);
                    found.into_iter().map(|(_, k)| (voice, k)).collect::<Vec<_>>()
                })
                .find(|found| found.len() > 1)
                .unwrap_or_default()
        };
        self.words = self.songs.map(|song| pick(song, 3));
        self.long = pick(self.songs[0], 10);
    }

    /// A short sample of the song on the green (0) or blue lane (1), and its place in the song in 16ths.
    pub fn word(&self, side: usize, which: usize) -> Option<(Voice, i32)> {
        let list = &self.words[side];
        list.get(which % list.len().max(1)).copied()
    }
    pub(super) fn long(&self, which: usize) -> Option<(Voice, i32)> {
        self.long.get(which % self.long.len().max(1)).copied()
    }
    /// The song on the green (0) or blue lane (1).
    pub fn song(&self, side: usize) -> usize {
        self.songs[side]
    }
    /// Number of samples to choose from, for the song on the green and on the blue lane.
    pub fn samples(&self) -> [usize; 2] {
        [0, 1].map(|side| self.words[side].len())
    }

    /// Whether the voice and the music of both songs can be told apart.
    pub fn works(&self) -> bool {
        !self.spots.is_empty() && self.words.iter().all(|w| !w.is_empty())
    }

    pub fn spot_at(&self, tick: Tick) -> Option<usize> {
        self.spots.iter().position(|s| (s.at..s.end).contains(&tick))
    }

    /// Brings a stem closer to the level the moves are balanced for: the voices and the tune in front of the beat. Not
    /// all the way, because the sections around it stay as they are.
    fn balance(&self, v: Voice) -> f32 {
        let aim: f32 = [0.15, 0.12, 0.17, 0.15][(v.part as usize).saturating_sub(1)];
        (aim / self.ear.of(v).level.max(1e-3)).powf(0.7).clamp(0.5, 1.8)
    }

    /// `taste` is how far down its list the sample of each song is taken from.
    pub fn make(&self, spot: usize, what: Move, taste: [usize; 2]) -> Made {
        let spot = &self.spots[spot];
        let mut t = Take::new(self, spot, taste);
        what.run(&mut t);
        let charts = [0, 1, 2, 3].map(|level| chart(&t.level(level).0, spot.at, spot.end));
        let mut puts = std::mem::take(&mut t.puts);
        for p in &mut puts {
            // What goes on where it was fades by itself.
            let goes_on = p.from == spot.at + spot.shift[p.voice.song.min(1)] + p.at * STEP;
            let fades = goes_on && self.ear.of(p.voice).fades(p.from.div_euclid(STEP), p.len, spot.fade);
            p.gain *= self.balance(p.voice) * if fades { 1.0 } else { spot.fade };
        }
        Made { what, span: (spot.at, spot.end), puts, charts, samples: t.samples }
    }

    /// All moves, the most fitting first. `before` are those of the sections before, which come later in the list.
    pub fn suited(&self, spot: usize, difficulty: Difficulty, before: &[Move]) -> Vec<Move> {
        let s = &self.spots[spot];
        let mut all: Vec<(f32, Move)> = Move::ALL
            .into_iter()
            .map(|m| {
                let mut t = Take::new(self, s, [0; 2]);
                m.run(&mut t);
                let (todo, lost) = t.level(difficulty as usize);
                let notes = chart(&todo, s.at, s.end).notes.len();
                let used = before.iter().filter(|b| **b == m).count() as f32;
                let just = before.iter().rev().take(2).any(|b| *b == m);
                let empty = lost as f32 / (lost + notes).max(1) as f32;
                let score = (m.suits() - s.energy as f32).abs()
                    + 0.25 * used
                    + if just { 0.6 } else { 0.0 }
                    + empty
                    + if notes == 0 { 9.0 } else { 0.0 };
                (score, m)
            })
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|a| a.1).collect()
    }
}

/// Fills in how much happens in each section, and returns how full each bar is.
fn energies(ear: &Ear, spots: &mut [Spot]) -> Vec<f32> {
    let raw: Vec<(f32, f32)> = spots
        .iter()
        .flat_map(|s| (0..(s.end - s.at + BAR - 1) / BAR).map(move |b| (s, b)))
        .map(|(s, b)| {
            let mean = |song: usize, part: Part| {
                let stem = ear.of(Voice { song, part });
                let from = (s.at + s.shift[song] + b * BAR).div_euclid(STEP);
                (from..from + 16).map(|k| stem.at(&stem.loud, k)).sum::<f32>() / 16.0
            };
            let tune = [0, 1].map(|song| mean(song, Part::Vocals).max(mean(song, Part::Other)));
            let full =
                0.45 * mean(s.drums, Part::Drums) + 0.2 * mean(s.drums, Part::Bass) + 0.35 * tune[0].max(tune[1]);
            (full, s.fade)
        })
        .collect();
    // The end of a song must not make its quiet parts look busy.
    let whole: Vec<f32> = raw.iter().filter(|r| r.1 == 1.0).map(|r| r.0).collect();
    let (low, high) = (percentile(&whole, 0.05), percentile(&whole, 0.95));
    // A song that is the same all the way through has no peaks.
    let range = (high - low).max(0.05);
    let bars: Vec<f32> = raw.iter().map(|(e, fade)| ((e * fade - low) / range).clamp(0.0, 1.0)).collect();
    let mut at = 0;
    for i in 0..spots.len() {
        let count = ((spots[i].end - spots[i].at + BAR - 1) / BAR) as usize;
        let mean = bars[at..at + count].iter().sum::<f32>() / count.max(1) as f32;
        at += count;
        spots[i].energy = if mean < 0.2 {
            0
        } else if mean < 0.65 {
            1
        } else {
            2
        };
        // The third busy section in a row steps back, so that a peak never wears out.
        if i >= 2 && spots[i - 2..=i].iter().all(|s| s.energy == 2) {
            spots[i].energy = 1;
        }
    }
    bars
}
