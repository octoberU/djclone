//! Describes the 3D scene behind the menus: a painted wall, a street and a turntable. `djc-gfx` has the models and
//! renders it. Metres, wall at z = 0, y up.

use crate::Color;
use glam::{Vec3, vec3};

#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub eye: Vec3,
    pub look: Vec3,
    /// Camera roll in radians.
    pub roll: f32,
    /// Canvas units per metre at a distance of one metre.
    pub focal: f32,
    pub time: f32,
    /// 0 to 1, drives the loudspeakers and the lamps.
    pub beat: f32,
    /// Overall brightness, 0 is black.
    pub light: f32,
    /// 0 with the street lamps on, 1 with only the coloured lights left.
    pub night: f32,
    /// Blur of the wall, 0 to 1.
    pub soft: f32,
    /// Color of the lamp that sweeps the wall.
    pub tint: Color,
    pub deck: Deck,
}

#[derive(Clone, Copy, Debug)]
pub struct Deck {
    /// Rotation of the record in radians.
    pub turn: f32,
    /// Tone arm: 0 on its rest, 1 on the record.
    pub arm: f32,
    pub label: Color,
}

/// Center of the record.
pub const RECORD: Vec3 = vec3(2.52, 1.075, 1.62);
pub const RECORD_RADIUS: f32 = 0.40;

impl Default for Stage {
    fn default() -> Self {
        Self {
            eye: vec3(0.0, 1.7, 7.5),
            look: vec3(0.0, 2.2, 0.0),
            roll: 0.0,
            focal: 1500.0,
            time: 0.0,
            beat: 0.0,
            light: 1.0,
            night: 0.0,
            soft: 0.0,
            tint: crate::rgb(0xc026a8),
            deck: Deck { turn: 0.0, arm: 0.0, label: crate::rgb(0xe0301e) },
        }
    }
}
