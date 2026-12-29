//! Playback, decoding and the song clock.
//!
//! [`AudioEngine`] owns the output thread and sends it commands. [`mixer::Mixer`] runs on that thread and must not
//! allocate, free or block.

mod activity;
mod clip;
mod clock;
mod effect;
mod engine;
mod filter;
pub mod flac;
pub mod mixer;
mod null;
mod pack;
mod pad;
mod plan;
mod scratch;
mod sinc;
mod store;
mod stretch;
mod tags;
mod wasapi;

pub use clip::Clip;
pub use clock::SongClock;
pub use effect::EffectSetup;
pub use engine::{AudioEngine, Backend, OutputInfo};
pub use mixer::{Music, STEM_BACKING, STEM_COUNT};
pub use pack::Pack;
pub use plan::{Line, Piece, Plan, Strip};
pub use stretch::{respeed, stretch};
pub use tags::{Tags, tags};
