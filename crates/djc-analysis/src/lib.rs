//! Tempo, beat and key detection, splitting by frequency, and waveforms to draw.

mod attacks;
mod beat;
mod key;
mod listen;
mod onsets;
mod split;
mod steps;
#[cfg(test)]
mod testing;
mod timing;
mod waveform;

pub use attacks::Attacks;
pub use beat::{Beat, evidence, find_beat, rank};
pub use key::find_scale;
pub use listen::{Heard, listen, loudness_gain};
pub use onsets::{EDGES, Onsets};
pub use split::split;
pub use steps::Steps;
pub use timing::{Point, Timing, read_points, tidy};
pub use waveform::Waveform;
