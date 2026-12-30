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

/// The sound output of the system. `run` plays the mixer until it is told to stop, and also stands in when there is no
/// device.
#[cfg_attr(windows, path = "wasapi.rs")]
#[cfg_attr(target_os = "linux", path = "alsa.rs")]
mod device;

pub use clip::Clip;
pub use clock::SongClock;
pub use effect::EffectSetup;
pub use engine::{AudioEngine, Backend, OutputInfo};
pub use mixer::{Music, STEM_BACKING, STEM_COUNT};
pub use pack::Pack;
pub use plan::{Line, Piece, Plan, Strip};
pub use stretch::{respeed, stretch};
pub use tags::{Tags, tags};
