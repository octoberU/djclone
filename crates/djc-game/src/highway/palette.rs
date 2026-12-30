//! Lane colors, sampled from cross-sections of the reference.

use djc_core::Lane;
use djc_ui::{Color, rgb, rgba};

/// The colors of one lane beam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub band: Color,
    pub core: Color,
    pub light: Color,
}

impl Beam {
    pub fn mix(self, to: Self, t: f32) -> Self {
        Self { band: self.band.mix(to.band, t), core: self.core.mix(to.core, t), light: self.light.mix(to.light, t) }
    }
}

/// A track that has not started.
pub const SILVER: Beam = Beam { band: rgb(0x808080), core: rgb(0xb8b8b8), light: rgba(0x2a2a2a, 1.0) };
/// Euphoria phrases.
pub const WHITE: Beam = Beam { band: rgb(0xe8eafc), core: rgb(0xffffff), light: rgba(0x8386a2, 1.0) };

/// Everything on the record during euphoria, and its fire.
pub const EUPHORIA: Beam = Beam { band: rgb(0x9fe6ff), core: rgb(0xffffff), light: rgba(0x2496d8, 1.0) };
pub const FIRE: (Color, Color) = (rgb(0x58ccff), rgb(0x1238c8));
/// Hits and lightning during euphoria.
pub const SPARK: Color = rgb(0x1f93e6);
/// The fire of a rewind.
pub const EMBER: (Color, Color) = (rgb(0xff9a3c), rgb(0xb02408));

pub const fn beam(lane: Lane) -> Beam {
    match lane {
        Lane::Green => Beam { band: rgb(0x4ed85c), core: rgb(0x9cf4a4), light: rgba(0x0a6c18, 1.0) },
        Lane::Red => Beam { band: rgb(0xff6e5e), core: rgb(0xffa99e), light: rgba(0x961a0c, 1.0) },
        Lane::Blue => Beam { band: rgb(0x68cdff), core: rgb(0xa6f8ff), light: rgba(0x1e6ca4, 1.0) },
    }
}

/// A track cut by a miss: darker and grayer.
pub fn dull(lane: Lane) -> Beam {
    let b = SILVER.mix(beam(lane), 0.3);
    Beam { band: b.band.scale(0.62), core: b.core.scale(0.66), light: b.light.scale(0.8) }
}

/// Where the other player of a battle has the lane.
pub fn resting(lane: Lane) -> Beam {
    let b = beam(lane);
    Beam { band: b.band.scale(0.20), core: b.core.scale(0.26), light: b.light.scale(0.25) }
}

/// The two players.
pub const TEAMS: [Color; 2] = [rgb(0x2468f4), rgb(0xf47a18)];

/// A lane the crossfader has cut out.
pub const fn dim(lane: Lane) -> Color {
    match lane {
        Lane::Green => rgb(0x0a5a18),
        Lane::Red => rgb(0x5a140c),
        Lane::Blue => rgb(0x0a4064),
    }
}

/// Dark, saturated body color of notes.
pub const fn body(lane: Lane) -> Color {
    match lane {
        Lane::Green => rgb(0x0c5a16),
        Lane::Red => rgb(0x7c140c),
        Lane::Blue => rgb(0x0e4166),
    }
}

/// Saturated highlight: LEDs, sparks, lightning.
pub const fn vivid(lane: Lane) -> Color {
    match lane {
        Lane::Green => rgb(0x1ee63c),
        Lane::Red => rgb(0xff2a18),
        Lane::Blue => rgb(0x22aaff),
    }
}
