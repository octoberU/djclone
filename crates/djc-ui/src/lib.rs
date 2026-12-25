//! UI without a graphics backend: draw list, SDF text, easing, flexbox layout, mouse and text input.
//!
//! [`Canvas`] records shapes and `djc-gfx` renders them. The 3D highway is part of the same ordered list, so everything
//! can be layered, glow and be drawn in perspective.

pub mod anim;
mod canvas;
mod color;
mod desk;
mod flex;
mod font;
mod line_edit;
mod stage;
mod stroke_font;

pub mod icon {
    pub use crate::stroke_font::{SCRATCH, SCRATCH_DOWN, SCRATCH_UP, SWAP};
    pub const ALL: [char; 4] = [SCRATCH, SCRATCH_UP, SCRATCH_DOWN, SWAP];
}

pub use canvas::{
    Beam, Canvas, Fill, POSTERS, Paint, Pattern, Print, Rect, Shape, ShapeKind, Vertex, homography, tilted,
};
pub use color::{Color, rgb, rgba};
pub use desk::{Clipboard, Cursor, Desk, Id, Key, Mods, MouseButton, Press, Touch};
pub use flex::{Flex, Layout};
pub use font::{ATLAS_SIZE, Align, Face, Fonts};
pub use glam::{Mat3, Vec2, Vec3, vec2, vec3};
pub use stage::{Deck, RECORD, RECORD_RADIUS, Stage};
