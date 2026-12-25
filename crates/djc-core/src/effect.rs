//! Effect zones: turning the dial inside one changes the sound and doubles the points.

use crate::chart::{Lane, Span};
use serde::{Deserialize, Serialize};

/// The effects of the original game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Lowpass to the left, highpass to the right.
    #[default]
    Filter,
    /// Loops the last part of a beat, shorter the further the dial is turned.
    BeatRoll,
    /// Like [`Self::BeatRoll`], but takes a new loop every beat.
    BeatRollAdvance,
    /// Gates the sound in time with the beat.
    Stutter,
    Delay,
    Flanger,
    Wah,
    RingMod,
    /// Comb filter tuned to a low note.
    Robot,
    /// Fewer bits and a lower sample rate.
    BitReduction,
}

impl Effect {
    pub const ALL: [Effect; 10] = [
        Effect::Filter,
        Effect::BeatRoll,
        Effect::BeatRollAdvance,
        Effect::Stutter,
        Effect::Delay,
        Effect::Flanger,
        Effect::Wah,
        Effect::RingMod,
        Effect::Robot,
        Effect::BitReduction,
    ];

    pub fn name(self) -> &'static str {
        ["Filter", "Beat roll", "Rolling beat", "Stutter", "Delay", "Flanger", "Wah", "Ring mod", "Robot", "Bit crush"]
            [self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectZone {
    #[serde(flatten)]
    pub span: Span,
    /// `None` is the whole mix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<Lane>,
    #[serde(default)]
    pub effect: Effect,
}

/// An [`EffectZone`] in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompiledEffect {
    pub start: f64,
    pub end: f64,
    pub lane: Option<Lane>,
    pub effect: Effect,
}

/// State of the dial inside a zone.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dial {
    /// Last hardware position. The dial has no end stops, so only differences are used.
    seen: Option<f32>,
    pub zone: Option<usize>,
    /// -1 to 1. Starts at 0 in every zone.
    pub amount: f32,
    travel: f32,
    moved: f64,
    /// Points are doubled until then.
    pub until: f64,
}

/// Amount per unit of position. A full turn is 2 units, so a sixth of a turn reaches the limit.
const REACH: f32 = 3.0;
/// Smaller movements are noise and do not count as turning.
const TREMBLE: f32 = 0.03;
/// Seconds. Movements further apart do not add up.
const PAUSE: f64 = 0.25;

impl Dial {
    pub fn enter(&mut self, zone: Option<usize>) {
        *self = Self { zone, seen: self.seen, until: f64::NEG_INFINITY, ..Self::default() };
    }

    /// `position` runs from -1 to 1 and wraps around. `hold` is how long turning counts after it stops.
    pub fn turn(&mut self, position: f32, t: f64, hold: f64) {
        let Some(before) = self.seen.replace(position) else { return };
        // Shortest way around the wrap from 1 to -1.
        let by = (position - before + 1.0).rem_euclid(2.0) - 1.0;
        if self.zone.is_none() || by == 0.0 {
            return;
        }
        self.amount = (self.amount + by * REACH).clamp(-1.0, 1.0);
        self.travel = by.abs() + if t - self.moved > PAUSE { 0.0 } else { self.travel };
        self.moved = t;
        if self.travel >= TREMBLE {
            self.until = t + hold;
        }
    }
}
