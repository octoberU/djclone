//! Building blocks for artwork that lies on the record.

use super::camera::{self, UNIT};
use djc_ui::{Beam, Canvas, Color, Paint, ShapeKind, vec2};

/// Angle step fine enough for curves to look smooth.
const STEP: f32 = 0.012;
/// Turns an angle into distance along the lane, in local units.
pub const ALONG: f32 = 5.17 * UNIT;

/// The effects dial pulls a line to a side. It leaves the knob straight, swings out and is back at an angle. On the way
/// it swells and lights up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bend {
    /// How far at most, added to the radius.
    pub by: f32,
    /// How much it swells and lights up, from 0 to 1.
    pub heat: f32,
    pub to: f32,
}

impl Bend {
    /// How much of it there is at an angle, from 0 to 1.
    fn share(self, angle: f32) -> f32 {
        if self.by == 0.0 {
            return 0.0;
        }
        let part = ((angle - camera::PLAY_ANGLE) / (self.to - camera::PLAY_ANGLE).max(1e-4)).clamp(0.0, 1.0);
        // Widest closer to the player, where it can be seen.
        let k = (part.powf(0.65) * std::f32::consts::PI).sin();
        k * k
    }

    fn at(self, angle: f32) -> f32 {
        self.by * self.share(angle)
    }
}

/// Where a line runs on the record.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub r: f32,
    pub bend: Bend,
}

impl From<f32> for Line {
    fn from(r: f32) -> Self {
        Self { r, bend: Bend::default() }
    }
}

impl Line {
    pub fn at(self, angle: f32) -> f32 {
        self.r + self.bend.at(angle)
    }
    fn step(self) -> f32 {
        if self.bend.by == 0.0 { STEP } else { STEP * 0.5 }
    }
}

/// Runs `draw` with local coordinates centered on a place on the record.
pub fn on_record(c: &mut Canvas, line: impl Into<Line>, angle: f32, height: f32, draw: impl FnOnce(&mut Canvas)) {
    let r = line.into().at(angle);
    c.scope(|c| {
        c.transform(camera::plane(r, angle, height)).fade(camera::haze(angle));
        draw(c);
    });
}

/// How far a lane's light reaches to its sides.
const REACH: f32 = 90.0;

/// How strong the extra light is, and how much further it reaches.
const HEAT: f32 = 0.16;
const HALO: f32 = 15.0;
/// How much wider a lane gets where it is bent the most.
const SWELL: f32 = 0.25;

/// Draws a part of a lane between two angles. Across, positions are relative to the radius `home`; along, they are
/// [`along`].
pub fn lane(c: &mut Canvas, home: Line, (from, to): (f32, f32), ends: bool, beam: &Beam, paint: &Paint) {
    if to <= from {
        return;
    }
    let (a, b) = if beam.joint[3] > 0.0 { (beam.joint[0], beam.joint[1]) } else { (beam.joint[0], beam.joint[0]) };
    let (left, right) = (a.min(b) - REACH, a.max(b) + REACH);
    // The near end sinks into the light of the knob.
    const SINK: f32 = 0.0045;
    let near = |a: f32| if ends { ((a - camera::PLAY_ANGLE) / SINK).clamp(0.0, 1.0) } else { 1.0 };
    let n = ((to - from) / home.step()).ceil().max(1.0) as usize;
    let mut angles: Vec<f32> = (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).collect();
    let sunk = camera::PLAY_ANGLE + SINK;
    if ends && from < sunk && sunk < to {
        angles.insert(angles.partition_point(|&a| a < sunk), sunk);
    }
    // It swells around its own middle, which is another one on each side of a joint. A step itself keeps its size.
    let [below, above, joint, depth] = beam.joint;
    let place = |a: f32| {
        let v = along(a);
        let (middle, clear) = if depth <= 0.0 {
            (below, 1.0)
        } else {
            let middle = if v > joint && !beam.spike { above } else { below };
            (middle, (((v - joint).abs() - depth) / 120.0).clamp(0.0, 1.0))
        };
        let wide = 1.0 + SWELL * home.bend.heat * home.bend.share(a) * clear;
        // As if the wider part was closer. That keeps the lines in it straight where the width changes.
        let edge =
            |x: f32| (camera::point(home.at(a) - (middle + (x - middle) * wide) / UNIT, a, 0.0) / wide, vec2(x, v));
        ([edge(left), edge(right)], camera::haze(a) * near(a))
    };
    c.beam(beam, paint, angles.iter().map(|&a| place(a)));
    if home.bend.heat < 0.01 || home.bend.by == 0.0 {
        return;
    }
    // More light of its own color, and a hot core.
    let djc_ui::Fill::Linear(band, core, _) = paint.fill else { return };
    let light = Paint { fill: djc_ui::Fill::Linear(band.fade(HEAT), core.mix(Color::WHITE, 0.35), 0.0), ..*paint };
    let light = light.glow(HALO, core.fade(HEAT)).additive();
    let rows = angles.iter().map(|&a| {
        let (edges, shade) = place(a);
        (edges, shade * home.bend.heat * home.bend.share(a))
    });
    c.beam(beam, &light, rows);
}

/// Distance along a lane from the receptors, in local units.
pub fn along(angle: f32) -> f32 {
    (angle - camera::PLAY_ANGLE) * ALONG
}

/// A rounded rectangle bent around the record between two angles.
pub fn sector(
    c: &mut Canvas,
    line: impl Into<Line>,
    angles: (f32, f32),
    height: f32,
    half: f32,
    radius: f32,
    paint: &Paint,
) {
    let line = line.into();
    let (near, far) = angles;
    let mid = (near + far) / 2.0;
    let size = vec2(half, (far - near) / 2.0 * ALONG);
    let pad = paint.glow.0 + paint.soft + 2.0;
    let (from, to) = ((near - pad / ALONG).max(camera::NEAR - 0.03), (far + pad / ALONG).min(camera::FAR));
    if to <= from || size.y <= 0.0 {
        return;
    }
    let n = ((to - from) / line.step()).ceil().max(1.0) as usize;
    let rows = (0..=n).map(|i| {
        let a = from + (to - from) * i as f32 / n as f32;
        let (x, y) = (half + pad, (mid - a) * ALONG);
        let edge = |x: f32| (camera::point(line.at(a) - x / UNIT, a, height), vec2(x, y));
        ([edge(-x), edge(x)], camera::haze(a))
    });
    c.strip(ShapeKind::Rect, size, radius, [0.0; 4], paint, rows);
}
