//! [`Chart`] is what is saved and edited, in ticks. [`Compiled`] is the same in seconds, for playing and drawing.

use crate::effect::{CompiledEffect, EffectZone};
use crate::time::{PPQ, TempoMap, Tick};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lane {
    Green,
    Red,
    Blue,
}

impl Lane {
    pub const ALL: [Lane; 3] = [Lane::Green, Lane::Red, Lane::Blue];
    pub fn index(self) -> usize {
        self as usize
    }
}

/// Which side of the mix the crossfader is on. Red is never faded out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FaderPos {
    /// Blue is cut.
    Left,
    #[default]
    Center,
    /// Green is cut.
    Right,
}

impl FaderPos {
    pub fn lane_audible(self, lane: Lane) -> bool {
        !matches!((self, lane), (FaderPos::Left, Lane::Blue) | (FaderPos::Right, Lane::Green))
    }

    /// Whether a crossfader that left `from` for `to` has got there, or even further.
    pub fn reached(self, from: FaderPos, to: FaderPos) -> bool {
        let (at, from, to) = (self as i32, from as i32, to as i32);
        if to > from { at >= to } else { at <= to }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScratchDir {
    #[default]
    Any,
    /// Push away from the player (positive platter motion).
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NoteKind {
    Tap,
    Hold {
        len: Tick,
    },
    /// Hold the button and move the platter once per `step` ticks.
    Scratch {
        len: Tick,
        #[serde(default = "default_step")]
        step: Tick,
        #[serde(default)]
        dir: ScratchDir,
    },
    /// Hold the button and keep the platter moving one way until the end.
    SlowScratch {
        len: Tick,
        dir: ScratchDir,
    },
    /// Hold the button. Any scratching inside earns a bonus.
    FreeScratch {
        len: Tick,
    },
    /// Red only. Every tap inside plays the sample at its start again. None are needed.
    Freestyle {
        len: Tick,
    },
}

/// A slow scratch is judged in parts of this length.
const SLOW_STEP: Tick = PPQ / 4;

fn default_step() -> Tick {
    PPQ / 2
}

impl NoteKind {
    pub fn len(self) -> Tick {
        match self {
            NoteKind::Tap => 0,
            NoteKind::Hold { len }
            | NoteKind::Scratch { len, .. }
            | NoteKind::SlowScratch { len, .. }
            | NoteKind::FreeScratch { len }
            | NoteKind::Freestyle { len } => len,
        }
    }
    /// Which way the platter must move. `None` if it is not judged.
    pub fn dir(self) -> Option<ScratchDir> {
        match self {
            NoteKind::Scratch { dir, .. } | NoteKind::SlowScratch { dir, .. } => Some(dir),
            _ => None,
        }
    }
    /// Whether the platter is used at all.
    pub fn scratches(self) -> bool {
        self.dir().is_some() || matches!(self, NoteKind::FreeScratch { .. })
    }
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
    /// Whether it may be left out: it gives points, but does not count as a note.
    pub fn is_free(self) -> bool {
        matches!(self, NoteKind::Freestyle { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub tick: Tick,
    pub lane: Lane,
    #[serde(flatten)]
    pub kind: NoteKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaderChange {
    pub tick: Tick,
    pub pos: FaderPos,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub tick: Tick,
    pub len: Tick,
}

/// A crossfade the game makes for the player, who leaves the crossfader where [`Chart::fader`] has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoFade {
    pub span: Span,
    pub pos: FaderPos,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
    Expert,
}

impl Difficulty {
    pub const ALL: [Difficulty; 4] = [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard, Difficulty::Expert];
    pub fn name(self) -> &'static str {
        ["Easy", "Medium", "Hard", "Expert"][self as usize]
    }
    pub fn file_stem(self) -> &'static str {
        ["easy", "medium", "hard", "expert"][self as usize]
    }
}

/// A quick crossfade: over to `pos` and straight back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spike {
    pub tick: Tick,
    pub pos: FaderPos,
    /// How long the other side is heard, or 0 for a moment. The discs say it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub len: Tick,
}

fn is_zero(len: &Tick) -> bool {
    *len == 0
}

impl From<FaderChange> for Spike {
    fn from(f: FaderChange) -> Self {
        Self { tick: f.tick, pos: f.pos, len: 0 }
    }
}

pub const CHART_VERSION: u32 = 1;
/// Nothing may start or end past this tick (about 20,000 beats), so tick arithmetic cannot overflow.
pub const MAX_TICK: Tick = 10_000_000;
const MAX_STEPS: Tick = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub version: u32,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub fader: Vec<FaderChange>,
    /// Quick crossfades: over to `pos` and straight back to where `fader` has it. In a row from side to side the lanes
    /// rest in the middle, so `fader` can go there on the tick of a spike. That is no move of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spikes: Vec<Spike>,
    /// Only heard, never judged or shown. Easier charts from the discs have them, so they are not saved.
    #[serde(skip)]
    pub auto_fader: Vec<AutoFade>,
    /// Zones where the player mixes the two songs freely. Moves of the crossfader inside are only a suggestion.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_fader: Vec<Span>,
    /// Optional visual overrides for automatic stem activity during free crossfades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix_green: Vec<Span>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix_blue: Vec<Span>,
    /// Phrases. Hitting everything inside one earns a bar of euphoria.
    #[serde(default)]
    pub euphoria: Vec<Span>,
    #[serde(default)]
    pub effects: Vec<EffectZone>,
    /// Who plays what in a battle mix from the discs. Not saved, and empty for all other charts.
    #[serde(skip)]
    pub turns: Vec<Turn>,
    /// Where the parts of a mix from the discs begin. Not saved.
    #[serde(skip)]
    pub sections: Vec<Tick>,
    /// Stretches of each lane that belong to the other player of a battle mix. See [`Chart::side`].
    #[serde(skip)]
    pub rests: [Vec<Span>; 3],
}

/// From a tick on, which of the two players has which lane in a battle mix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub tick: Tick,
    /// By lane, then by player.
    pub lanes: [[bool; 2]; 3],
    /// A checkpoint ends here, and the next one begins.
    pub checkpoint: bool,
}

impl Default for Chart {
    fn default() -> Self {
        Self {
            version: CHART_VERSION,
            notes: vec![],
            fader: vec![],
            spikes: vec![],
            auto_fader: vec![],
            free_fader: vec![],
            mix_green: vec![],
            mix_blue: vec![],
            euphoria: vec![],
            effects: vec![],
            turns: vec![],
            sections: vec![],
            rests: Default::default(),
        }
    }
}

/// Some notes of the battle mixes come a little before the turn they belong to.
const EARLY: Tick = PPQ / 32;

impl Chart {
    /// The part of one player, 0 or 1, in a battle mix. Any other chart is the same for both.
    pub fn side(&self, who: usize) -> Self {
        let mut c = self.clone();
        if self.turns.is_empty() {
            return c;
        }
        let has = |tick: Tick, lane: usize| {
            let now = self.turns.partition_point(|t| t.tick <= tick + EARLY).max(1) - 1;
            self.turns[now].lanes[lane][who]
        };
        c.notes.retain(|n| has(n.tick, n.lane.index()));
        // Beyond the last turn nothing changes any more.
        let edges: Vec<_> = self.turns.iter().map(|t| t.tick).chain([MAX_TICK]).collect();
        let stretches = |keep: &dyn Fn(&Turn) -> bool| {
            let mut out: Vec<Span> = vec![];
            for (turn, edge) in self.turns.iter().zip(edges.windows(2)).filter(|(t, _)| keep(t)) {
                match out.last_mut() {
                    Some(last) if last.tick + last.len == turn.tick => last.len += edge[1] - edge[0],
                    _ if edge[1] > edge[0] => out.push(Span { tick: edge[0], len: edge[1] - edge[0] }),
                    _ => {}
                }
            }
            out
        };
        c.rests = std::array::from_fn(|lane| stretches(&|t| !t.lanes[lane][who]));
        let cut = |span: Span, own: &[Span]| -> Vec<Span> {
            let parts = own.iter().map(|o| (o.tick.max(span.tick), (o.tick + o.len).min(span.tick + span.len)));
            // Shorter ones cannot be played.
            parts.filter(|(from, to)| to - from >= PPQ / 2).map(|(tick, to)| Span { tick, len: to - tick }).collect()
        };
        let own: [Vec<Span>; 3] = std::array::from_fn(|lane| stretches(&|t| t.lanes[lane][who]));
        let any = stretches(&|t| t.lanes.iter().any(|l| l[who]));
        let sides = stretches(&|t| t.lanes[0][who] || t.lanes[2][who]);
        c.free_fader = self.free_fader.iter().flat_map(|&s| cut(s, &sides)).collect();
        c.effects = self
            .effects
            .iter()
            .flat_map(|e| {
                let own = e.lane.map_or(&any, |l| &own[l.index()]);
                cut(e.span, own).into_iter().map(|span| EffectZone { span, ..*e })
            })
            .collect();
        let mine = |tick: Tick| has(tick, 0) || has(tick, 2);
        c.euphoria.retain(|p| {
            let inside = |t: Tick| (p.tick..p.tick + p.len).contains(&t);
            c.notes.iter().any(|n| inside(n.tick) && !n.kind.is_free()) || self.moves().any(|t| inside(t) && mine(t))
        });
        c
    }

    /// Ticks at which the checkpoints of a battle end. The last one ends with the mix.
    pub fn checkpoints(&self) -> Vec<Tick> {
        let end = self.notes.iter().map(|n| n.tick + n.kind.len().max(1)).max().unwrap_or(0);
        let turns: Vec<_> = self.turns.iter().filter(|t| t.checkpoint).map(|t| t.tick).collect();
        let bars = PPQ * 4;
        let mut marks = if !turns.is_empty() {
            turns
        } else if self.sections.len() > 3 {
            self.sections.clone()
        } else {
            (1..).map(|i| i * 8 * bars).take_while(|&t| t < end).collect()
        };
        marks.sort_unstable();
        // Each needs something to play, for whoever has it.
        let mut from = Tick::MIN;
        marks.retain(|&to| {
            let some = to >= 2 * bars
                && end - to >= bars
                && self.notes.iter().filter(|n| (from..to).contains(&n.tick) && !n.kind.is_free()).count() >= 6;
            if some {
                from = to;
            }
            some
        });
        marks.push(end);
        marks
    }

    /// When the crossfader moves, spikes included.
    pub fn moves(&self) -> impl Iterator<Item = Tick> {
        self.fader.iter().map(|f| f.tick).chain(self.spikes.iter().map(|s| s.tick))
    }

    /// Sorts everything by time and drops crossfades that change nothing. Call before saving.
    pub fn normalize(&mut self) {
        self.notes.sort_by_key(|n| (n.tick, n.lane.index()));
        self.fader.sort_by_key(|f| f.tick);
        let mut pos = FaderPos::Center;
        self.fader.retain(|f| std::mem::replace(&mut pos, f.pos) != f.pos);
        self.spikes.sort_by_key(|f| f.tick);
        let fader = std::mem::take(&mut self.fader);
        self.spikes.retain(|s| at(&fader, s.tick) != s.pos);
        self.fader = fader;
        self.auto_fader.sort_by_key(|a| a.span.tick);
        self.free_fader.sort_by_key(|s| s.tick);
        self.mix_green.sort_by_key(|s| s.tick);
        self.mix_blue.sort_by_key(|s| s.tick);
        self.euphoria.sort_by_key(|s| s.tick);
        self.effects.sort_by_key(|e| e.span.tick);
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.notes.is_empty() {
            return Err("chart has no notes".into());
        }
        self.check()
    }

    /// Like [`Self::validate`], but allows an empty chart, for the editor.
    pub fn check(&self) -> Result<(), String> {
        if self.version != CHART_VERSION {
            return Err(format!("chart version {} is not supported (expected {CHART_VERSION})", self.version));
        }
        let too_late = |tick: Tick, len: Tick| tick > MAX_TICK || len > MAX_TICK || tick.saturating_add(len) > MAX_TICK;
        if self.notes.iter().any(|n| too_late(n.tick, n.kind.len()))
            || self.moves().any(|t| t > MAX_TICK)
            || self.spikes.iter().any(|s| !(0..=MAX_TICK).contains(&s.len))
            || self.spans().any(|s| too_late(s.tick, s.len))
        {
            return Err(format!("chart runs past tick {MAX_TICK}"));
        }
        let mut free_from = [Tick::MIN; 3];
        let mut last = Tick::MIN;
        for n in &self.notes {
            if n.tick < 0 || n.tick < last {
                return Err(format!("note at tick {} is negative or out of order", n.tick));
            }
            last = n.tick;
            if !matches!(n.kind, NoteKind::Tap) && n.kind.len() <= 0 {
                return Err(format!("note at tick {} needs a positive length", n.tick));
            }
            if let NoteKind::Scratch { len, step, .. } = n.kind
                && (step <= 0 || step > len)
            {
                return Err(format!("scratch at tick {} has step {step} outside 1..={len}", n.tick));
            }
            if n.kind.dir().is_some() && steps_of(n.kind) > MAX_STEPS {
                return Err(format!("scratch at tick {} has more than {MAX_STEPS} steps", n.tick));
            }
            if matches!(n.kind, NoteKind::SlowScratch { dir: ScratchDir::Any, .. }) {
                return Err(format!("slow scratch at tick {} needs a direction", n.tick));
            }
            let free = &mut free_from[n.lane.index()];
            if n.tick < *free {
                return Err(format!("{:?} notes overlap at tick {}", n.lane, n.tick));
            }
            *free = n.tick + n.kind.len().max(1);
        }
        if self.fader.windows(2).any(|w| w[1].tick <= w[0].tick) || self.fader.iter().any(|f| f.tick < 0) {
            return Err("fader changes must be in increasing, non-negative tick order".into());
        }
        if self.spikes.windows(2).any(|w| w[1].tick <= w[0].tick) || self.spikes.iter().any(|s| s.tick < 0) {
            return Err("spikes must be in increasing, non-negative tick order".into());
        }
        let clash = |s: &&Spike| {
            self.fader.binary_search_by_key(&s.tick, |f| f.tick).is_ok_and(|i| {
                self.fader[i].pos != FaderPos::Center
                    || s.pos == FaderPos::Center
                    || at(&self.fader[..i], s.tick) == s.pos
            })
        };
        if let Some(s) = self.spikes.iter().find(clash) {
            return Err(format!("the crossfader has two moves at tick {}", s.tick));
        }
        let effects = self.effects.iter().map(|e| e.span).collect();
        let auto_fader = self.auto_fader.iter().map(|a| a.span).collect();
        for (name, spans) in [
            ("euphoria", &self.euphoria),
            ("effects", &effects),
            ("automatic crossfade", &auto_fader),
            ("free fader", &self.free_fader),
            ("green cues", &self.mix_green),
            ("blue cues", &self.mix_blue),
        ] {
            if spans.iter().any(|s| s.len <= 0 || s.tick < 0)
                || spans.windows(2).any(|w| w[1].tick < w[0].tick + w[0].len)
            {
                return Err(format!("{name} spans must be positive, ordered and not overlap"));
            }
        }
        Ok(())
    }

    fn spans(&self) -> impl Iterator<Item = &Span> {
        self.euphoria
            .iter()
            .chain(self.effects.iter().map(|e| &e.span))
            .chain(self.auto_fader.iter().map(|a| &a.span))
            .chain(&self.free_fader)
            .chain(&self.mix_green)
            .chain(&self.mix_blue)
    }

    /// Whether the player mixes freely at a tick.
    pub fn free_at(&self, tick: Tick) -> bool {
        self.free_fader.iter().any(|s| (s.tick..s.tick + s.len).contains(&tick))
    }

    pub fn compile(&self, tempo: &TempoMap) -> Result<Compiled, String> {
        tempo.validate()?;
        self.check()?;
        let sec = |t: Tick| tempo.seconds(t);
        let spans = |v: &[Span]| v.iter().map(|s| (sec(s.tick), sec(s.tick + s.len))).collect::<Vec<_>>();
        let phrase_of = |t: Tick| self.euphoria.iter().position(|s| (s.tick..s.tick + s.len).contains(&t));
        // Nothing in a freestyle can go wrong.
        let rests = |lane: usize, t: Tick| self.rests[lane].iter().any(|s| (s.tick..s.tick + s.len).contains(&t));
        let move_in = |t: Tick| {
            let free = self.free_at(t) || (rests(0, t) && rests(2, t));
            (free, phrase_of(t).filter(|_| !free))
        };
        let notes = self
            .notes
            .iter()
            .map(|n| {
                let steps = match n.kind {
                    NoteKind::Scratch { .. } | NoteKind::SlowScratch { .. } => {
                        let (len, count) = (n.kind.len() as f64, steps_of(n.kind));
                        (0..=count).map(|i| tempo.seconds_f(n.tick as f64 + i as f64 * len / count as f64)).collect()
                    }
                    // Long, long, short, the rhythm of many samples.
                    NoteKind::Freestyle { len } => {
                        let taps =
                            (0..len).step_by(2 * PPQ as usize).flat_map(|t| [t, t + 3 * PPQ / 4, t + 3 * PPQ / 2]);
                        taps.filter(|&t| t < len).map(|t| sec(n.tick + t)).collect()
                    }
                    _ => vec![],
                };
                CompiledNote {
                    start: sec(n.tick),
                    end: sec(n.tick + n.kind.len()),
                    lane: n.lane,
                    kind: n.kind,
                    beats: n.kind.len() as f64 / PPQ as f64,
                    steps,
                    phrase: phrase_of(n.tick).filter(|_| !n.kind.is_free()),
                }
            })
            .collect::<Vec<_>>();
        let fader: Vec<_> = self
            .fader
            .iter()
            .map(|f| {
                let (free, phrase) = move_in(f.tick);
                let joined = self.spikes.binary_search_by_key(&f.tick, |s| s.tick).is_ok();
                CompiledFade { time: sec(f.tick), pos: f.pos, free, joined, phrase: phrase.filter(|_| !joined) }
            })
            .collect();
        let mut spikes: Vec<_> = self
            .spikes
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (time, from) = (sec(s.tick), at(&self.fader, s.tick));
                let before = i.checked_sub(1).map(|i| self.spikes[i]);
                let before = before.filter(|b| b.len > 0 && b.tick + b.len == s.tick && b.pos != s.pos);
                let came = before.map_or_else(|| at(&self.fader, s.tick - 1), |b| b.pos);
                let (free, phrase) = move_in(s.tick);
                let until = if s.len > 0 { sec(s.tick + s.len) } else { f64::INFINITY };
                CompiledSpike { time, until, from, came, pos: s.pos, free, phrase }
            })
            .filter(|s| s.from != s.pos)
            .collect();
        // Back before the next move.
        for i in 0..spikes.len() {
            let time = spikes[i].time;
            let next = fader.iter().map(|f: &CompiledFade| f.time).find(|&t| t > time).unwrap_or(f64::INFINITY);
            let next = next.min(spikes.get(i + 1).map_or(f64::INFINITY, |s: &CompiledSpike| s.time));
            let until = &mut spikes[i].until;
            *until = if until.is_finite() { until.min(next) } else { (time + SPIKE).min(time + (next - time) * 0.5) };
        }
        let auto_fader =
            self.auto_fader.iter().map(|a| (sec(a.span.tick), sec(a.span.tick + a.span.len), a.pos)).collect();
        let free_fader = spans(&self.free_fader);
        let ends = notes.iter().map(|n: &CompiledNote| n.end).chain(free_fader.iter().map(|z| z.1));
        let end = ends.fold(0.0, f64::max);
        // Shown from its first note to the end of its last, not as wide as it was drawn.
        let mut euphoria = spans(&self.euphoria);
        for (i, span) in euphoria.iter_mut().enumerate() {
            let inside = notes.iter().filter(|n: &&CompiledNote| n.phrase == Some(i));
            if let Some(lit) = inside.map(|n| (n.start, n.end)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
                *span = lit;
            }
        }
        let effects = self
            .effects
            .iter()
            .map(|e| CompiledEffect {
                start: sec(e.span.tick),
                end: sec(e.span.tick + e.span.len),
                lane: e.lane,
                effect: e.effect,
            })
            .collect();
        let mut mix_markers = vec![];
        for (lane, cues) in [(Lane::Green, &self.mix_green), (Lane::Blue, &self.mix_blue)] {
            mix_markers.extend(cues.iter().map(|s| (lane, sec(s.tick), sec(s.tick + s.len))));
        }
        mix_markers.sort_by(|a, b| a.1.total_cmp(&b.1));
        Ok(Compiled {
            notes,
            fader,
            spikes,
            auto_fader,
            free_fader,
            mix_markers,
            euphoria,
            effects,
            rests: self.rests.each_ref().map(|r| spans(r)),
            end,
            tempo: tempo.clone(),
        })
    }
}

/// Seconds a spike lasts that does not say how long it is.
const SPIKE: f64 = 0.10;

/// Where `fader` is at a tick.
fn at(fader: &[FaderChange], tick: Tick) -> FaderPos {
    fader.iter().rev().find(|f| f.tick <= tick).map_or(FaderPos::Center, |f| f.pos)
}

const CUTS: usize = 10;

/// Where the crossfader is heard in the next moment, for the mixer to be exactly in time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cuts {
    steps: [(f64, FaderPos); CUTS],
    len: usize,
}

impl Cuts {
    pub fn at(&self, t: f64) -> FaderPos {
        let steps = &self.steps[..self.len];
        steps[steps.partition_point(|s| s.0 <= t).max(1) - 1].1
    }
}

fn steps_of(kind: NoteKind) -> Tick {
    let step = if let NoteKind::Scratch { step, .. } = kind { step } else { SLOW_STEP };
    (kind.len() / step).max(1)
}

#[derive(Clone, Debug)]
pub struct CompiledNote {
    pub start: f64,
    pub end: f64,
    pub lane: Lane,
    pub kind: NoteKind,
    pub beats: f64,
    /// Scratch step boundaries: one more than there are steps. For a freestyle, when the bot taps. Empty for other
    /// kinds.
    pub steps: Vec<f64>,
    pub phrase: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct CompiledFade {
    pub time: f64,
    pub pos: FaderPos,
    /// Only suggested, as the player mixes freely here.
    pub free: bool,
    /// Part of the spike at the same time.
    pub joined: bool,
    pub phrase: Option<usize>,
}

impl CompiledFade {
    /// Whether the player has to make it.
    pub fn judged(&self) -> bool {
        !self.free && !self.joined
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CompiledSpike {
    pub time: f64,
    /// Until then the other side is heard.
    pub until: f64,
    /// Where the lanes are before and after it.
    pub from: FaderPos,
    /// Where the crossfader comes from: `from`, or the other side in a row from side to side.
    pub came: FaderPos,
    pub pos: FaderPos,
    pub free: bool,
    pub phrase: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub notes: Vec<CompiledNote>,
    pub fader: Vec<CompiledFade>,
    pub spikes: Vec<CompiledSpike>,
    pub auto_fader: Vec<(f64, f64, FaderPos)>,
    pub free_fader: Vec<(f64, f64)>,
    pub mix_markers: Vec<(Lane, f64, f64)>,
    /// Start of the first note and end of the last note of each phrase.
    pub euphoria: Vec<(f64, f64)>,
    pub effects: Vec<CompiledEffect>,
    /// When each lane belongs to the other player of a battle mix.
    pub rests: [Vec<(f64, f64)>; 3],
    pub end: f64,
    pub tempo: TempoMap,
}

impl Compiled {
    /// Where the chart wants the fader.
    /// When the next song of a set begins: on the beat that this one ends with. The music of the discs is made for that,
    /// it dies away from there on, and the next one starts at once.
    pub fn out(&self) -> f64 {
        let beat = |t: f64| self.tempo.beat(t);
        // The end of a long note is a beat of its own, a stroke or a tap only begins on one.
        let notes = self.notes.iter().map(|n| if beat(n.end) - beat(n.start) > 0.99 { n.end } else { n.start });
        let note = notes.fold(0.0, f64::max);
        let fade = self.fader.last().map_or(0.0, |f| f.time);
        let last = beat(note.max(fade));
        // Short bridges between two songs are cut off anywhere, together with the crossfade.
        let eighth = last * 8.0;
        if fade > note && (eighth - eighth.round()).abs() > 0.05 {
            return fade;
        }
        self.tempo.seconds_f((last - 0.02).ceil() * PPQ as f64)
    }

    pub fn fader_at(&self, t: f64) -> FaderPos {
        let i = self.fader.partition_point(|f| f.time <= t);
        if i == 0 { FaderPos::Center } else { self.fader[i - 1].pos }
    }

    /// Like [`Self::fader_at`], but moves with the spikes.
    pub fn mix_at(&self, t: f64) -> FaderPos {
        let i = self.spikes.partition_point(|s| s.time <= t);
        self.spikes[..i].last().filter(|s| t < s.until).map_or_else(|| self.fader_at(t), |s| s.pos)
    }

    /// What is heard between two times if everything is played as written.
    pub fn cuts(&self, from: f64, to: f64) -> Cuts {
        let inside = |t: &f64| (from..to).contains(t) && *t > from;
        let spikes = &self.spikes[self.spikes.partition_point(|s| s.until < from)..];
        let auto = &self.auto_fader[self.auto_fader.partition_point(|a| a.1 < from)..];
        let fades = &self.fader[self.fader.partition_point(|f| f.time < from)..];
        // Goes on from where it was before the first one.
        let mut cuts = Cuts { steps: [(f64::NEG_INFINITY, self.played_at(from)); CUTS], len: 1 };
        let mut last = from;
        while cuts.len < CUTS {
            let after = |t: &f64| inside(t) && *t > last;
            let spikes = spikes.iter().take_while(|s| s.time < to).flat_map(|s| [s.time, s.until]);
            let auto = auto.iter().take_while(|a| a.0 < to).flat_map(|a| [a.0, a.1]);
            let fades = fades.iter().map(|f| f.time).take_while(|&t| t < to);
            let next = spikes.chain(auto).chain(fades).filter(after).fold(f64::INFINITY, f64::min);
            if next == f64::INFINITY {
                break;
            }
            last = next;
            let pos = self.played_at(next);
            if pos != cuts.steps[cuts.len - 1].1 {
                cuts.steps[cuts.len] = (next, pos);
                cuts.len += 1;
            }
        }
        cuts
    }

    fn played_at(&self, t: f64) -> FaderPos {
        self.auto_at(t).unwrap_or_else(|| self.mix_at(t))
    }

    /// Where the game has the crossfader, if it moves it for the player now.
    pub fn auto_at(&self, t: f64) -> Option<FaderPos> {
        let i = self.auto_fader.partition_point(|a| a.0 <= t).checked_sub(1)?;
        let (_, end, pos) = self.auto_fader[i];
        (t < end).then_some(pos)
    }

    /// Index of the zone where the player mixes freely.
    pub fn free_at(&self, t: f64) -> Option<usize> {
        let i = self.free_fader.partition_point(|z| z.0 <= t).checked_sub(1)?;
        (t < self.free_fader[i].1).then_some(i)
    }

    /// Whether a lane belongs to the other player now.
    pub fn resting(&self, lane: Lane, t: f64) -> bool {
        let rests = &self.rests[lane.index()];
        let i = rests.partition_point(|r| r.0 <= t);
        i > 0 && t < rests[i - 1].1
    }

    /// Whether the other player has both lanes that the crossfader moves, so that it does not matter where it is.
    pub fn fader_rests(&self, t: f64) -> bool {
        self.resting(Lane::Green, t) && self.resting(Lane::Blue, t)
    }

    /// Index of the effect zone.
    pub fn effect_at(&self, t: f64) -> Option<usize> {
        let i = self.effects.partition_point(|e| e.start <= t).checked_sub(1)?;
        (t < self.effects[i].end).then_some(i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::effect::Effect;

    fn note(tick: Tick, lane: Lane, kind: NoteKind) -> Note {
        Note { tick, lane, kind }
    }

    #[test]
    fn overlap_and_order_are_rejected() {
        let mut c = Chart {
            notes: vec![note(0, Lane::Green, NoteKind::Hold { len: 480 }), note(240, Lane::Green, NoteKind::Tap)],
            ..Default::default()
        };
        assert!(c.validate().unwrap_err().contains("overlap"));
        c.notes[1].lane = Lane::Blue;
        c.validate().unwrap();
        c.notes.swap(0, 1);
        assert!(c.validate().is_err());
        c.normalize();
        c.validate().unwrap();
    }

    #[test]
    fn extreme_values_fail_cleanly() {
        let c =
            Chart { notes: vec![note(Tick::MAX - 1, Lane::Red, NoteKind::Hold { len: 480 })], ..Default::default() };
        assert!(c.validate().is_err());
        let c = Chart { notes: vec![note(Tick::MIN, Lane::Red, NoteKind::Hold { len: -1 })], ..Default::default() };
        assert!(c.validate().is_err());
    }

    #[test]
    fn normalize_drops_redundant_fades() {
        let f = |tick, pos| FaderChange { tick, pos };
        let mut c = Chart {
            fader: vec![f(0, FaderPos::Center), f(10, FaderPos::Left), f(20, FaderPos::Left), f(30, FaderPos::Right)],
            ..Default::default()
        };
        c.normalize();
        assert_eq!(c.fader, vec![f(10, FaderPos::Left), f(30, FaderPos::Right)]);
    }

    #[test]
    fn spikes_go_over_and_come_back() {
        let f = |tick, pos| FaderChange { tick, pos };
        let mut c = Chart {
            fader: vec![f(960, FaderPos::Left)],
            spikes: [f(1200, FaderPos::Left), f(480, FaderPos::Right), f(1440, FaderPos::Center)]
                .map(Spike::from)
                .to_vec(),
            ..Default::default()
        };
        c.normalize();
        // One that stays where it is does nothing.
        assert_eq!(c.spikes, [f(480, FaderPos::Right), f(1440, FaderPos::Center)].map(Spike::from));
        let k = c.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        assert_eq!(k.spikes[1].from, FaderPos::Left);
        let at = |t| k.mix_at(t);
        use FaderPos::*;
        assert_eq!([0.4, 0.55, 0.7, 1.4, 1.55, 1.7].map(at), [Center, Right, Center, Left, Center, Left]);
        assert_eq!(k.fader_at(0.55), Center);
        c.spikes[0].tick = 960;
        assert!(c.check().is_err());
    }

    #[test]
    fn charts_without_spikes_are_saved_as_before() {
        assert!(!serde_json::to_string(&Chart::default()).unwrap().contains("spikes"));
    }

    #[test]
    fn effect_zones_of_older_charts_filter_the_whole_mix() {
        let c: Chart = serde_json::from_str(r#"{ "version": 1, "notes": [], "effects": [{ "tick": 480, "len": 960 }, { "tick": 1920, "len": 480, "lane": "blue", "effect": "beat_roll" }] }"#).unwrap();
        assert_eq!(
            c.effects,
            [
                EffectZone { span: Span { tick: 480, len: 960 }, lane: None, effect: Effect::Filter },
                EffectZone { span: Span { tick: 1920, len: 480 }, lane: Some(Lane::Blue), effect: Effect::BeatRoll }
            ]
        );
        let k = c.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        assert_eq!([0.4, 0.5, 1.4, 1.5, 2.1].map(|t| k.effect_at(t)), [None, Some(0), Some(0), None, Some(1)]);
    }

    #[test]
    fn a_phrase_is_lit_from_its_first_note_to_its_last() {
        let notes = vec![
            note(480, Lane::Red, NoteKind::Tap),
            note(960, Lane::Blue, NoteKind::Hold { len: 480 }),
            note(3000, Lane::Red, NoteKind::Tap),
        ];
        let c = Chart {
            notes,
            euphoria: vec![Span { tick: 0, len: 1920 }, Span { tick: 1920, len: 960 }],
            ..Default::default()
        };
        let k = c.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        // The second one is empty and stays as drawn.
        assert_eq!(k.euphoria, vec![(0.5, 1.5), (2.0, 3.0)]);
    }

    #[test]
    fn scratch_steps_cover_the_note() {
        let c = Chart {
            notes: vec![note(480, Lane::Blue, NoteKind::Scratch { len: 960, step: 240, dir: ScratchDir::Any })],
            ..Default::default()
        };
        let k = c.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        assert_eq!(k.notes[0].steps, vec![0.5, 0.75, 1.0, 1.25, 1.5]);
    }
}
