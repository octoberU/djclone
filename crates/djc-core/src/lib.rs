//! Charts, judging and scoring. Reads no clock, device or file: timestamped inputs go in and events come out, so
//! the same inputs always give the same result.

pub mod battle;
pub mod bot;
pub mod chart;
pub mod effect;
pub mod engine;
pub mod power;
pub mod replay;
pub mod rules;
pub mod scale;
pub mod time;

pub use battle::{Battle, Clash, Rival};
pub use bot::perfect_run;
pub use chart::{
    AutoFade, Chart, Compiled, CompiledNote, CompiledSpike, Cuts, Difficulty, FaderChange, FaderPos, Lane, Note,
    NoteKind, ScratchDir, Span, Spike, Turn,
};
pub use effect::{CompiledEffect, Effect, EffectZone};
pub use engine::{Action, Event, Freestyle, Input, LaneState, Phase, Session, Stats, Tally};
pub use power::Power;
pub use replay::{Playback, Recorder, Replay};
pub use rules::Rules;
pub use scale::Scale;
pub use time::{PPQ, TempoChange, TempoMap, Tick};
