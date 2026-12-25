//! Building blocks for artwork that lies on the record.

use super::camera::{self, UNIT};
use djc_ui::{Beam, Canvas, Paint, ShapeKind, vec2};

/// Angle step fine enough for curves to look smooth.
const STEP: f32 = 0.012;
/// Turns an angle into distance along the lane, in local units.
pub const ALONG: f32 = 5.17 * UNIT;

/// Runs `draw` with local coordinates centered on a place on the record.
pub fn on_record(c: &mut Canvas, r: f32, angle: f32, height: f32, draw: impl FnOnce(&mut Canvas)) {
    c.scope(|c| {
        c.transform(camera::plane(r, angle, height)).fade(camera::haze(angle));
        draw(c);
    });
}

/// How far a lane's light reaches to its sides.
const REACH: f32 = 90.0;

/// Draws a part of a lane between two angles. Across, positions are relative to the radius `home`; along, they are
/// [`along`].
pub fn lane(c: &mut Canvas, home: f32, (from, to): (f32, f32), ends: bool, beam: &Beam, paint: &Paint) {
    if to <= from {
        return;
    }
    let (a, b) = if beam.joint[3] > 0.0 { (beam.joint[0], beam.joint[1]) } else { (beam.joint[0], beam.joint[0]) };
    let (left, right) = (a.min(b) - REACH, a.max(b) + REACH);
    // The near end sinks into the light of the knob.
    const SINK: f32 = 0.0045;
    let near = |a: f32| if ends { ((a - camera::PLAY_ANGLE) / SINK).clamp(0.0, 1.0) } else { 1.0 };
    let n = ((to - from) / STEP).ceil().max(1.0) as usize;
    let mut angles: Vec<f32> = (0..=n).map(|i| from + (to - from) * i as f32 / n as f32).collect();
    let sunk = camera::PLAY_ANGLE + SINK;
    if ends && from < sunk && sunk < to {
        angles.insert(angles.partition_point(|&a| a < sunk), sunk);
    }
    let rows = angles.into_iter().map(|a| {
        let edge = |x: f32| (camera::point(home - x / UNIT, a, 0.0), vec2(x, along(a)));
        ([edge(left), edge(right)], camera::haze(a) * near(a))
    });
    c.beam(beam, paint, rows);
}

/// Distance along a lane from the receptors, in local units.
pub fn along(angle: f32) -> f32 {
    (angle - camera::PLAY_ANGLE) * ALONG
}

/// A rounded rectangle bent around the record between two angles.
pub fn sector(c: &mut Canvas, r: f32, angles: (f32, f32), height: f32, half: f32, radius: f32, paint: &Paint) {
    let (near, far) = angles;
    let mid = (near + far) / 2.0;
    let size = vec2(half, (far - near) / 2.0 * ALONG);
    let pad = paint.glow.0 + paint.soft + 2.0;
    let (from, to) = ((near - pad / ALONG).max(camera::NEAR - 0.03), (far + pad / ALONG).min(camera::FAR));
    if to <= from || size.y <= 0.0 {
        return;
    }
    let n = ((to - from) / STEP).ceil().max(1.0) as usize;
    let rows = (0..=n).map(|i| {
        let a = from + (to - from) * i as f32 / n as f32;
        let (x, y) = (half + pad, (mid - a) * ALONG);
        let edge = |x: f32| (camera::point(r - x / UNIT, a, height), vec2(x, y));
        ([edge(-x), edge(x)], camera::haze(a))
    });
    c.strip(ShapeKind::Rect, size, radius, [0.0; 4], paint, rows);
}
