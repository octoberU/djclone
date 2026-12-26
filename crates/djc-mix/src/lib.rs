//! Turns a mix into sound.
//!
//! * [`Materials`] loads every song and stem and stretches them to the tempo of the mix.
//! * [`plan`] converts clips into a playback plan for the audio engine.
//! * [`bake`] renders that plan into the song folder.
//! * [`Export`] packs a finished song into a zip file.

mod bake;
mod ear;
mod export;
mod limiter;
mod material;
mod plan;
#[cfg(test)]
mod testing;
mod want;

pub use bake::{Bake, bake, fingerprint, is_baked};
pub use ear::listen;
pub use export::{Export, export};
pub use material::{Material, Materials, State};
pub use plan::{Ears, plan, speeds};
pub use want::{StemFiles, Want, wanted, wanted_with};

/// Sample rate of all mixing, the native rate of most sound cards.
pub const RATE: u32 = 48_000;
