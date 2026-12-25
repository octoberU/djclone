//! The fixed camera, solved from the reference video.
//!
//! The highway is a spinning record. A place on it is a radius (which lane), an angle (distance from the player)
//! and a height above the surface, all in units of the solved camera.

use djc_ui::{Mat3, Vec2, Vec3, vec3};

const PITCH: f32 = 0.93511;
const ROLL: f32 = 0.03894;
const FOCAL: f32 = 632.46657;
/// Below one half because the reference is 16:9 stretched to 16:10.
const ASPECT: f32 = 0.50247;
const CENTER: (f32, f32) = (5.11829, -0.52327);

/// How fast the record turns at normal lane speed, radians per second.
pub const TURN_RATE: f32 = 0.19813;
/// Angle of the receptors, where notes are played.
pub const PLAY_ANGLE: f32 = 0.0395;
/// Beyond this angle the record fades into the distance.
pub const FAR: f32 = 0.385;
/// Angle where the record leaves the bottom of the screen.
pub const NEAR: f32 = 0.004;
/// Local drawing units per world unit in [`plane`].
pub const UNIT: f32 = 1000.0;

/// Canvas position of a world point, homogeneous.
fn project(x: f32, y: f32, z: f32) -> Vec3 {
    let ((sp, cp), (sr, cr)) = (PITCH.sin_cos(), ROLL.sin_cos());
    let d = -y * sp + z * cp;
    let up = -y * cp - z * sp;
    vec3(960.0 * d + FOCAL * (cr * x + sr * up), 600.0 * d + FOCAL * ASPECT * (-sr * x + cr * up), d)
}

/// Canvas position of a point on the record, homogeneous.
pub fn point(r: f32, angle: f32, height: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    let mut p = project(CENTER.0 - r * c, -1.0, CENTER.1 + r * s);
    if height != 0.0 {
        p.y -= height * lift(r, angle) * p.z;
    }
    p
}

/// How far one unit of height moves something up the picture.
///
/// The camera was solved from flat things only, so its own vertical leans near the player. In the reference things
/// stand straight up; by how much follows from how flat circles look there.
fn lift(r: f32, angle: f32) -> f32 {
    /// The reference is drawn for 16:9 and stretched to 16:10.
    const TALL: f32 = 16.0 / 9.0 / 1.6;
    let here = screen(r, angle, 0.0);
    let wide = screen(r - 0.01, angle, 0.0).distance(here) / 0.01;
    let deep = screen(r, angle + 0.002, 0.0).distance(here) / (0.002 * r);
    let flat = (deep / wide / TALL).min(0.95);
    wide * TALL * (1.0 - flat * flat).sqrt()
}

pub fn screen(r: f32, angle: f32, height: f32) -> Vec2 {
    let p = point(r, angle, height);
    p.truncate() / p.z
}

/// The place on the record's surface under a canvas position: radius and angle.
pub fn unproject(at: Vec2) -> Option<(f32, f32)> {
    // `project` is linear, and the surface fixes y, so two equations are left for x and z.
    let base = project(0.0, -1.0, 0.0);
    let (x, z) = (project(1.0, 0.0, 0.0), project(0.0, 0.0, 1.0));
    let row = |v: Vec3| (v.x - at.x * v.z, v.y - at.y * v.z);
    let ((a, d), (b, e), (p, q)) = (row(x), row(z), row(base));
    let det = a * e - b * d;
    if det.abs() < 1e-3 {
        return None;
    }
    let (x, z) = ((b * q - e * p) / det, (d * p - a * q) / det);
    let (side, along) = (CENTER.0 - x, z - CENTER.1);
    let place = (side.hypot(along), along.atan2(side));
    // Above the horizon the same line meets the surface behind the camera.
    ((base + project(1.0, 0.0, 0.0) * x + project(0.0, 0.0, 1.0) * z).z > 0.0 && place.1.abs() < 1.0).then_some(place)
}

/// Transform that lays flat artwork on the record. Local x points right, y toward the player,
/// in thousandths of a world unit from the given place.
pub fn plane(r: f32, angle: f32, height: f32) -> Mat3 {
    let (s, c) = angle.sin_cos();
    let origin = point(r, angle, height);
    // `project` is linear, so directions are differences of projected points.
    let zero = project(0.0, 0.0, 0.0);
    let right = project(c, 0.0, -s) - zero;
    let near = project(-s, 0.0, -c) - zero;
    Mat3::from_cols(right / UNIT, near / UNIT, origin)
}

/// Brightness at an angle: things fade in out of the distance.
pub fn haze(angle: f32) -> f32 {
    let t = ((FAR - angle) / 0.085).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_ui::vec2;

    #[test]
    fn receptors_land_where_the_video_has_them() {
        for (r, x, y) in [(5.29855, 814.0, 1038.0), (5.16848, 947.0, 1040.0), (5.03922, 1080.0, 1042.0)] {
            let p = screen(r, PLAY_ANGLE, 0.0);
            assert!(p.distance(vec2(x, y)) < 3.0, "{p}");
        }
    }

    #[test]
    fn height_is_straight_up_at_any_distance() {
        for a in [PLAY_ANGLE, 0.1, 0.2, 0.35] {
            let (low, high) = (screen(5.17, a, 0.0), screen(5.17, a, 0.016));
            let radius = screen(5.17 - 0.053, a, 0.0).x - low.x;
            assert!((high.x - low.x).abs() < 0.01);
            // As measured in the video: a gem's face sits a fifth to a third of its radius above its foot.
            let k = (low.y - high.y) / radius;
            assert!((0.18..0.36).contains(&k), "{k} at {a}");
        }
    }

    #[test]
    fn places_can_be_read_back_from_the_screen() {
        for (r, a) in [(5.3, PLAY_ANGLE), (4.95, 0.2), (5.39, 0.37), (5.17, NEAR)] {
            let (r2, a2) = unproject(screen(r, a, 0.0)).unwrap();
            assert!((r - r2).abs() < 1e-3 && (a - a2).abs() < 1e-3, "{r} {a} became {r2} {a2}");
        }
        assert_eq!(unproject(vec2(960.0, -4000.0)), None);
    }

    #[test]
    fn plane_agrees_with_points() {
        let m = plane(5.1, 0.2, 0.0);
        let p = m * vec3(10.0, 0.0, 1.0);
        let q = screen(5.09, 0.2, 0.0);
        assert!((p.truncate() / p.z).distance(q) < 0.01);
        let near = m * vec3(0.0, 20.0, 1.0);
        assert!(near.y / near.z > q.y, "local y must point at the player");
    }
}
