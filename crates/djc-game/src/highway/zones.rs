//! Effect zones: the lanes the dial affects split open under an orange arc. A notch in the arc shows how far the
//! dial is turned. Measured on pictures of DJ Hero 2, in thousandths of a world unit.

use super::camera::{self, FAR, PLAY_ANGLE, UNIT};
use super::track::{self, LANES};
use djc_core::{CompiledEffect, FaderPos, Lane};
use djc_ui::{Canvas, Color, Paint, ShapeKind, Vec2, rgb, vec2};

pub const ORANGE: Color = rgb(0xffa62e);
const INSIDE: Color = rgb(0xb8690c);
const INSIDE_LIT: Color = rgb(0xff9a1c);

/// Distance from the outer lanes to the feet of the arc.
const MARGIN: f32 = 46.0;
const THICK: f32 = 15.0;
const LINE: f32 = 3.2;
/// Half the width of the notch.
const NOTCH: f32 = 10.0;

/// One zone as it is seen now.
pub struct View<'a> {
    pub zone: &'a CompiledEffect,
    /// Where it starts. While it is played the arc stays with the knobs.
    pub start: f32,
    /// How far the dial is turned, from -1 to 1.
    pub amount: f32,
    /// Whether the dial is turning, which doubles the points.
    pub turned: bool,
    /// Goes to 0 as the zone ends.
    pub strength: f32,
    pub clock: f32,
}

/// The outline of an arc: a flat top between two quarter ellipses.
struct Arc {
    /// Radius of its middle on the record.
    middle: f32,
    half: f32,
    corner: f32,
    height: f32,
}

impl Arc {
    /// It covers every place its lanes can be, wherever the crossfader is.
    fn over(lane: Option<Lane>) -> Self {
        let on = LANES.into_iter().filter(|&l| lane.is_none_or(|z| z == l));
        let places = on.flat_map(|l| [FaderPos::Left, FaderPos::Center, FaderPos::Right].map(|p| track::radius(l, p)));
        let (inner, outer) = places.fold((f32::MAX, f32::MIN), |(a, b), r| (a.min(r), b.max(r)));
        let half = (outer - inner) / 2.0 * UNIT + MARGIN;
        let (corner, height) = if lane.is_none() { (86.0, 88.0) } else { (half * 0.78, 66.0) };
        // The red lane stays in one place, but its knob needs the room.
        let (half, corner) = if half < 70.0 { (70.0, 56.0) } else { (half, corner) };
        Self { middle: (inner + outer) / 2.0, half, corner, height }
    }

    fn quarter(&self) -> f32 {
        // Close enough to the length of a quarter of an ellipse.
        std::f32::consts::FRAC_PI_2 * ((self.corner * self.corner + self.height * self.height) / 2.0).sqrt()
    }
    /// Half its length.
    fn long(&self) -> f32 {
        self.quarter() + self.half - self.corner
    }

    /// The place at a distance from the top, right being positive, and the direction out of the arc there.
    fn at(&self, s: f32) -> (Vec2, Vec2) {
        let flat = self.half - self.corner;
        let round = ((s.abs() - flat) / self.quarter()).clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
        let (sin, cos) = round.sin_cos();
        let side = if s < 0.0 { -1.0 } else { 1.0 };
        let x = s.abs().min(flat) + self.corner * sin;
        let out = vec2(sin / self.corner, cos / self.height).normalize();
        (vec2(x * side, cos * self.height), vec2(out.x * side, out.y))
    }
}

pub fn arc(c: &mut Canvas, v: &View) {
    let angle = v.start.max(PLAY_ANGLE);
    if angle >= FAR {
        return;
    }
    let arc = Arc::over(v.zone.lane);
    // Pulses slowly until the dial turns, and shines while it does.
    let beat = 0.5 + 0.5 * (v.clock * 7.0).sin();
    let (inside, light) =
        if v.turned { (INSIDE_LIT, 0.55 + 0.25 * beat) } else { (INSIDE.mix(INSIDE_LIT, 0.25 * beat), 0.22) };
    let paint = Paint::from(inside)
        .stroke(LINE, if v.turned { ORANGE.mix(rgb(0xffffff), 0.35) } else { ORANGE })
        .glow(12.0, ORANGE.fade(light));
    let long = arc.long();
    let notch = v.amount * long * 0.8;
    // Enough steps for the curve, and sharp corners for the notch.
    let mut steps: Vec<f32> =
        (0..=64).map(|k| long * (k as f32 / 32.0 - 1.0)).filter(|s| (s - notch).abs() > NOTCH).collect();
    steps.extend((-4..=4).map(|k| notch + NOTCH * k as f32 / 4.0));
    steps.sort_by(f32::total_cmp);

    let strength = camera::haze(angle) * v.strength;
    let out = THICK / 2.0 + paint.glow.0 + 2.0;
    // A faint reflection on the record.
    for (up, faint) in [(-1.0, 0.07), (1.0, 1.0)] {
        let rows = steps.iter().map(|&s| {
            let (p, normal) = arc.at(s);
            // At the notch the outer edge comes down to the inner one.
            let dip = (1.0 - (s - notch).abs() / NOTCH).max(0.0);
            let place = |x: f32| {
                let far = x - if x > 0.0 { dip * (THICK - LINE) * (2.0 * out) / (THICK / 2.0 + out) } else { 0.0 };
                let q = p + normal * far;
                (camera::point(arc.middle - q.x / UNIT, angle, up * q.y / UNIT), vec2(x, s))
            };
            // The feet fade out instead of touching the record.
            let feet = (p.y / arc.height * 2.6).clamp(0.0, 1.0);
            ([place(-out), place(out)], strength * faint * feet)
        });
        c.strip(ShapeKind::Rect, vec2(THICK / 2.0, long + 40.0), 0.0, [0.0; 4], &paint, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arcs_run_from_foot_to_foot_over_their_lanes() {
        for lane in [None, Some(Lane::Green), Some(Lane::Red), Some(Lane::Blue)] {
            let a = Arc::over(lane);
            let (l, r) = (a.at(-a.long()).0, a.at(a.long()).0);
            assert!(
                (l.x + a.half).abs() < 0.1 && (r.x - a.half).abs() < 0.1 && l.y.abs() < 0.1 && r.y.abs() < 0.1,
                "{lane:?}"
            );
            assert!((a.at(0.0).0.y - a.height).abs() < 1e-3);
            for l in LANES.into_iter().filter(|&l| lane.is_none_or(|z| z == l)) {
                for p in [FaderPos::Left, FaderPos::Center, FaderPos::Right] {
                    assert!((track::radius(l, p) - a.middle).abs() * UNIT < a.half - 30.0);
                }
            }
        }
    }
}
