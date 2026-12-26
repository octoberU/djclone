//! Moves for assisted mapping: four bars of sound and notes that are made together.
//!
//! A move takes pieces of both songs, puts them on the lanes, and has notes that play them, for every difficulty. The
//! sound is the same for all of them. One idea at a time, one hand at a time, with room in between; how much happens
//! follows the energy of the music. The user picks the move, nothing here chooses.

mod apply;
mod board;
mod list;
mod take;
#[cfg(test)]
mod tests;

pub use apply::{stems, tape};
pub use board::{Board, Spot};
pub use list::Move;

use crate::mix::{Route, Voice};
use djc_core::{Chart, PPQ, Tick};

/// Moves are made of 16ths.
pub const STEP: Tick = PPQ / 4;
/// Length of a section in 16ths.
pub const LEN: i32 = 64;
pub const SECTION: Tick = LEN * STEP;

/// What one stem does in every 16th of its song.
#[derive(Clone, Debug, Default)]
pub struct Stem {
    /// The 16th of the first value, counted from the first bar of the song.
    pub first: i32,
    /// Loudness, 1 for the loud parts of this stem.
    pub loud: Vec<f32>,
    /// The same for its first 50 ms, where a note has to be heard.
    pub start: Vec<f32>,
    /// How clearly something begins there, 1 for the clear ones.
    pub hit: Vec<f32>,
    /// Loudness of the loud parts, as a root mean square.
    pub level: f32,
}

impl Stem {
    /// Whether it is no louder than that in a stretch.
    fn fades(&self, from: i32, len: i32, to: f32) -> bool {
        (from..from + len).map(|k| self.at(&self.loud, k)).sum::<f32>() <= 1.2 * to * len as f32
    }
    fn at(&self, of: &[f32], step: i32) -> f32 {
        step.checked_sub(self.first).and_then(|i| of.get(usize::try_from(i).ok()?)).copied().unwrap_or(0.0)
    }
}

/// Drums, bass, vocals and the rest of both songs.
#[derive(Clone, Debug, Default)]
pub struct Ear(pub [[Stem; 4]; 2]);

impl Ear {
    fn of(&self, v: Voice) -> &Stem {
        &self.0[v.song.min(1)][(v.part as usize).saturating_sub(1)]
    }
}

/// A piece of a song on a lane. In 16ths from the start of the section.
#[derive(Clone, Debug, PartialEq)]
struct Put {
    voice: Voice,
    lane: Route,
    at: i32,
    len: i32,
    /// Where it starts in its song, in ticks.
    from: Tick,
    gain: f32,
    /// Played by the player: goes to the samples of the mix.
    sample: bool,
}

/// A finished move, ready to be placed.
#[derive(Clone, Debug)]
pub struct Made {
    pub what: Move,
    /// Start and end in ticks. Shorter than [`SECTION`] where the song ends.
    pub span: (Tick, Tick),
    puts: Vec<Put>,
    /// By difficulty, in ticks of the song.
    charts: [Chart; 4],
    /// Whether it uses the sample that was chosen for the song on the green and on the blue lane.
    pub samples: [bool; 2],
}
