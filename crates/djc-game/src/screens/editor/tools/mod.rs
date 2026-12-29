//! Compose tools. A tool turns the mouse position into a [`Proposal`] with the changed chart. Compose draws it
//! as a ghost and applies the same proposal on release, so the preview always matches the result.

mod crossfade;
mod effects;
mod euphoria;
mod free_scratch;
mod freestyle;
mod hold;
mod scratch;
mod select;
mod spike;
mod tap;

use djc_core::{Chart, Effect, FaderPos, Lane, NoteKind, PPQ, ScratchDir, Span, TempoMap, Tick};
use djc_edit::notes::{self, Edit, Item, Phrase, Refused, Stroke};

/// Rows of the note strip, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Row {
    Fader,
    Green,
    Red,
    Blue,
    Euphoria,
    Effects,
}

impl Row {
    pub const ALL: [Row; 6] = [Row::Fader, Row::Green, Row::Red, Row::Blue, Row::Euphoria, Row::Effects];

    pub fn of(lane: Lane) -> Self {
        [Row::Green, Row::Red, Row::Blue][lane.index()]
    }
    pub fn lane(self) -> Option<Lane> {
        Lane::ALL.into_iter().find(|&l| Row::of(l) == self)
    }
    fn holds(i: Item) -> Self {
        match i {
            Item::Note(_, lane) => Row::of(lane),
            Item::Fade(_) | Item::Spike(_) | Item::Phrase(Phrase::Mixing, _) => Row::Fader,
            Item::Phrase(Phrase::Euphoria, _) => Row::Euphoria,
            Item::Phrase(Phrase::Effects, _) => Row::Effects,
            Item::Phrase(Phrase::GreenCue, _) => Row::Green,
            Item::Phrase(Phrase::BlueCue, _) => Row::Blue,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// Ticks between lines.
    pub step: Tick,
    /// Shift is held, no snapping.
    pub free: bool,
}

impl Grid {
    /// Not before tick 0.
    fn snap(self, exact: f64) -> Tick {
        let step = if self.free { 1.0 } else { self.step as f64 };
        ((exact / step).round() * step).max(0.0) as Tick
    }
}

/// Chart position under the mouse, on the highway or the strip.
#[derive(Clone, Copy, Debug)]
pub struct Aim {
    /// Ticks, unsnapped.
    pub exact: f64,
    pub grid: Grid,
    /// The nearest row, also from beside the lanes.
    pub row: Row,
    pub lane: Option<Lane>,
    /// Fader position for this place.
    pub side: FaderPos,
    /// Grab distance in ticks.
    pub reach: f64,
    /// On the strip, which also has rows for the crossfader and phrases.
    pub flat: bool,
}

impl Aim {
    pub fn tick(&self) -> Tick {
        self.grid.snap(self.exact)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Hover,
    /// Pressed, but not moved yet.
    Press,
    Drag,
}

/// Input of a tool.
pub struct Scene<'a> {
    pub chart: &'a Chart,
    pub options: &'a Options,
    pub selection: &'a [Item],
    /// Ctrl is held.
    pub adding: bool,
    pub phase: Phase,
    /// Where the button went down. Same as `to` while hovering.
    pub from: Aim,
    pub to: Aim,
}

impl Scene<'_> {
    /// Start and end of the drag, in order.
    fn ends(&self) -> (Tick, Tick) {
        let (a, b) = (self.from.tick(), self.to.tick());
        (a.min(b), a.max(b))
    }

    /// The drag widened to whole bars, or exact without snapping.
    fn bars(&self) -> Span {
        let grid = self.to.grid;
        if grid.free {
            let (a, b) = self.ends();
            return Span { tick: a, len: (b - a).max(grid.step) };
        }
        let bar = (4 * PPQ) as f64;
        let (a, b) = (self.from.exact.min(self.to.exact), self.from.exact.max(self.to.exact));
        let first = (a / bar).floor().max(0.0);
        let last = (b / bar).ceil().max(first + 1.0);
        Span { tick: (first * bar) as Tick, len: ((last - first) * bar) as Tick }
    }
}

/// Tool settings from the options panel.
#[derive(Clone, Debug)]
pub struct Options {
    pub dir: ScratchDir,
    /// Index into [`STROKES`].
    pub spacing: usize,
    /// One slow stroke instead of many.
    pub long: bool,
    /// `None` uses the side the mouse is on.
    pub side: Option<FaderPos>,
    /// For new effect zones. `on: None` is the whole mix.
    pub effect: Effect,
    pub on: Option<Lane>,
}

impl Default for Options {
    fn default() -> Self {
        Self { dir: ScratchDir::Any, spacing: 1, long: false, side: None, effect: Effect::default(), on: None }
    }
}

/// Scratch strokes per beat.
pub const STROKES: [(Tick, &str); 6] = [(1, "1/1"), (2, "1/2"), (3, "1/3"), (4, "1/4"), (6, "1/6"), (8, "1/8")];

impl Options {
    pub fn step(&self) -> Tick {
        PPQ / STROKES[self.spacing].0
    }
    pub fn stroke(&self) -> Stroke {
        if self.long { Stroke::Long } else { Stroke::Every(self.step()) }
    }
    pub fn set(&mut self, dir: Option<ScratchDir>, stroke: Option<Stroke>) {
        if let Some(dir) = dir {
            self.dir = dir;
            self.long &= dir != ScratchDir::Any;
        }
        match stroke {
            Some(Stroke::Long) => {
                self.long = true;
                if self.dir == ScratchDir::Any {
                    self.dir = ScratchDir::Up;
                }
            }
            Some(Stroke::Every(step)) => {
                self.long = false;
                self.spacing = STROKES.iter().position(|s| PPQ / s.0 == step).unwrap_or(self.spacing);
            }
            None => {}
        }
    }
    /// Positive is closer together.
    pub fn space(&mut self, by: i32) {
        self.spacing = (self.spacing as i32 + by).clamp(0, STROKES.len() as i32 - 1) as usize;
    }
    pub fn turn(&mut self) {
        self.dir = match self.dir {
            ScratchDir::Any => ScratchDir::Up,
            ScratchDir::Up => ScratchDir::Down,
            ScratchDir::Down if self.long => ScratchDir::Up,
            ScratchDir::Down => ScratchDir::Any,
        };
    }
}

/// What releasing the button would do.
pub struct Proposal {
    /// Name in the undo list.
    pub what: &'static str,
    /// Text beside the pointer.
    pub words: String,
    /// `None` changes nothing.
    pub change: Result<Option<Edit>, Refused>,
    pub select: Option<Vec<Item>>,
    /// Corners of the selection box.
    pub frame: Option<(Aim, Aim)>,
    /// Item under the mouse, and whether by its end.
    pub touching: Option<(Item, bool)>,
}

impl Proposal {
    fn new(what: &'static str, words: impl Into<String>, change: Result<Edit, Refused>) -> Self {
        Self { change: change.map(Some), ..Self::none(what, words) }
    }
    /// Items to highlight: the one under the mouse, or those in the box.
    pub fn lit(&self) -> &[Item] {
        match (&self.frame, &self.select, &self.touching) {
            (Some(_), Some(items), _) => items,
            (_, _, Some((i, _))) => std::slice::from_ref(i),
            _ => &[],
        }
    }
    fn none(what: &'static str, words: impl Into<String>) -> Self {
        Self { what, words: words.into(), change: Ok(None), select: None, frame: None, touching: None }
    }
}

pub trait Tool {
    fn propose(&self, s: &Scene) -> Option<Proposal>;

    /// What a right click removes if several items are in one place.
    fn prefers(&self) -> Row {
        Row::Green
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Select,
    Tap,
    Hold,
    Scratch,
    FreeScratch,
    Crossfade,
    Spike,
    Euphoria,
    Effects,
    Freestyle,
}

impl Kind {
    /// In the order of the number keys.
    pub const ALL: [Kind; 10] = [
        Kind::Select,
        Kind::Tap,
        Kind::Hold,
        Kind::Scratch,
        Kind::FreeScratch,
        Kind::Crossfade,
        Kind::Spike,
        Kind::Euphoria,
        Kind::Effects,
        Kind::Freestyle,
    ];

    /// The number key that chooses it.
    pub fn key(self) -> char {
        char::from(b'0' + (self as u8 + 1) % 10)
    }

    pub fn name(self) -> &'static str {
        ["Select", "Tap", "Hold", "Scratch", "Free scratch", "Crossfade", "Spike", "Euphoria", "Effects", "Freestyle"]
            [self as usize]
    }

    pub fn tip(self) -> &'static str {
        match self {
            Kind::Select => "Click or drag a box. Drag to move, drag an end to resize. Ctrl adds.",
            Kind::Tap => "Click a lane. Drag along it to fill at the beat snap.",
            Kind::Hold => "Press at the start and drag to the end.",
            Kind::Scratch => {
                "Click for one stroke, drag for more. The wheel changes the spacing while you drag, X the direction. \
                 One long stroke is a slow scratch in one direction."
            }
            Kind::FreeScratch => "Press at the start and drag to the end. Scratches as the player likes.",
            Kind::Crossfade => {
                "Click the green, red or blue side to move the fader there. Drag to have it come back at the end."
            }
            Kind::Spike => {
                "Click a side to flick the fader over and straight back. Drag for a quick row of them at the beat snap."
            }
            Kind::Euphoria => "Drag over bars. Hitting every note inside earns euphoria.",
            Kind::Freestyle => "Red for samples. Green or blue for a free mix. Drag inside to override cues.",
            Kind::Effects => "Drag over bars where turning the effects dial changes the sound and doubles the points.",
        }
    }

    pub fn tool(self) -> &'static dyn Tool {
        match self {
            Kind::Select => &select::Select,
            Kind::Tap => &tap::Tap,
            Kind::Hold => &hold::Hold,
            Kind::Scratch => &scratch::Scratch,
            Kind::FreeScratch => &free_scratch::FreeScratch,
            Kind::Crossfade => &crossfade::Crossfade,
            Kind::Spike => &spike::Spike,
            Kind::Euphoria => &euphoria::Euphoria,
            Kind::Effects => &effects::Effects,
            Kind::Freestyle => &freestyle::Freestyle,
        }
    }
}

/// The nearest item within reach. On the highway `prefers` breaks ties.
pub fn find(chart: &Chart, aim: &Aim, prefers: Row) -> Option<Item> {
    let rows: Vec<Row> = if aim.flat {
        vec![aim.row]
    } else if prefers.lane().is_some() {
        aim.lane.map(Row::of).into_iter().chain([Row::Fader]).collect()
    } else {
        vec![prefers]
    };
    rows.into_iter().find_map(|row| {
        // By distance, then by distance to the start for items on top of each other.
        let distance = |a: Tick, b: Tick| {
            let (a, b) = (a as f64, b as f64);
            ((a - aim.exact).max(aim.exact - b).max(0.0), (aim.exact - a).abs())
        };
        let near = in_row(chart, row).map(|(i, a, b)| (distance(a, b), i)).filter(|(d, _)| d.0 <= aim.reach);
        near.min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1))).map(|(_, i)| i)
    })
}

fn in_row(chart: &Chart, row: Row) -> impl Iterator<Item = (Item, Tick, Tick)> {
    notes::extents(chart).filter(move |e| Row::holds(e.0) == row)
}

/// "1 beat", "2.5 beats", "3 bars".
pub fn length(len: Tick) -> String {
    let beats = len as f64 / PPQ as f64;
    let (n, unit) = if beats >= 4.0 && beats % 4.0 == 0.0 { (beats / 4.0, "bar") } else { (beats, "beat") };
    count((n * 100.0).round() / 100.0, unit)
}

pub fn count(n: f64, of: &str) -> String {
    format!("{n} {of}{}", if n == 1.0 { "" } else { "s" })
}

/// A long note between press and pointer, in either direction.
fn stretch(s: &Scene, what: &'static str, kind: fn(Tick) -> NoteKind) -> Option<Proposal> {
    let (a, b) = s.ends();
    let len = (b - a).max(s.to.grid.step);
    Some(Proposal::new(
        what,
        length(len),
        notes::place(s.chart, djc_core::Note { tick: a, lane: s.from.lane?, kind: kind(len) }),
    ))
}

/// Seconds to ticks around `at`.
pub fn ticks_in(tempo: &TempoMap, at: f64, seconds: f64) -> f64 {
    tempo.ticks(at + seconds) - tempo.ticks(at)
}
