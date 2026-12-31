//! Notes and receptors: stacks of flat shapes at rising heights, which the camera turns into solids.

use super::camera::{self, UNIT};
use super::draw::{ALONG, Bend, Line, on_record, sector};
use super::palette;
use super::track;
use djc_core::{FaderPos, Lane, NoteKind, ScratchDir};
use djc_ui::{Canvas, Color, Paint, Rect, ShapeKind, Vec2, rgb, rgba, vec2};

/// Radius of a gem's foot.
const GEM: f32 = 53.0;
/// Half the width of a scratch tile: its colored rim, its chrome edge and its face.
const TILE: [f32; 3] = [66.0, 59.0, 48.0];
/// Half the width of the channel of a scratch zone.
const ZONE: f32 = 68.0;
/// Heights of the chrome foot and of the face of every note.
const FOOT: f32 = 6.0;
const FACE: f32 = 14.0;
/// Half the length of an isolated stroke on the record.
const STROKE: f32 = 52.0;

/// Colors of a note: its lane's, lit white in a euphoria phrase, or gray once missed.
#[derive(Clone, Copy)]
pub struct Skin {
    pub body: Color,
    pub rim: Color,
    pub light: Color,
    pub line: Color,
}

impl Skin {
    /// Bleached by euphoria, as much as `k`.
    pub fn bleach(self, k: f32) -> Self {
        let to = palette::EUPHORIA;
        Self {
            body: self.body.mix(rgb(0x1f7fb4), k),
            rim: self.rim.mix(to.band, k),
            light: self.light.mix(to.light, k),
            line: self.line.mix(to.core, k),
        }
    }

    pub fn new(lane: Lane, phrase: bool, missed: bool) -> Self {
        let own = Self {
            body: palette::body(lane),
            rim: palette::beam(lane).band.scale(0.72),
            light: palette::vivid(lane).fade(0.85),
            line: palette::beam(lane).core,
        };
        if missed {
            Self { body: rgb(0x2a2a2a), rim: rgb(0x4a4a4a), light: rgba(0x606060, 0.3), line: rgb(0x8a8a8a) }
        } else if phrase {
            Self { light: rgb(0xdadcff), line: rgb(0xffffff), ..own }
        } else {
            own
        }
    }
}

fn mm(units: f32) -> f32 {
    units / UNIT
}

/// Local units along a lane to an angle.
fn turn(units: f32) -> f32 {
    units / ALONG
}

pub fn gem(c: &mut Canvas, r: Line, angle: f32, skin: Skin) {
    on_record(c, r, angle, 0.0, |c| c.circle(Vec2::ZERO, GEM, Paint::from(rgba(0, 0.9)).glow(11.0, skin.light)));
    for i in 0..5 {
        let k = i as f32 / 4.0;
        let (left, right) = (rgb(0x808080).scale(0.7 + 0.4 * k), rgb(0xf2f2f2).scale(0.7 + 0.3 * k));
        on_record(c, r, angle, mm(k * FOOT), |c| c.circle(Vec2::ZERO, GEM - 1.5 * k, Paint::horizontal(left, right)));
    }
    // The colored wall narrows toward the face.
    for i in 0..9 {
        let k = i as f32 / 8.0;
        on_record(c, r, angle, mm(FOOT + k * (FACE - FOOT)), |c| {
            c.circle(Vec2::ZERO, GEM - 4.5 - 9.0 * k, skin.body.scale(1.05 + 0.40 * k))
        });
    }
    on_record(c, r, angle, mm(FACE), |c| {
        c.circle(Vec2::ZERO, 38.5, Paint::vertical(rgb(0xf6f6f6), rgb(0xdadada)).soft(0.8));
        c.circle(Vec2::ZERO, 23.0, Paint::from(skin.body.scale(0.95)).soft(1.2));
    });
}

/// Angle between the near end of a scratch strip and the place of its note. The end reaches the hit line that much early.
pub fn overhang(kind: NoteKind) -> f32 {
    turn(match kind {
        NoteKind::Scratch { dir: ScratchDir::Up | ScratchDir::Down, .. } => 8.0,
        _ => STROKE,
    })
}

/// The marks on a scratch strip. Different arrows can belong to different
/// scored notes even though they share the same curved face.
pub(super) struct Stroke {
    pub angle: f32,
    pub dir: ScratchDir,
    pub hit: bool,
    /// Sustained arrows and bidirectional bands have a charted end.
    pub end: Option<f32>,
}

fn mark(c: &mut Canvas, r: Line, angle: f32, dir: ScratchDir, pitch: f32) {
    if !(camera::NEAR - 0.03..camera::FAR).contains(&angle) {
        return;
    }
    // Only compress the ink in very tight runs. The bevel stays continuous.
    on_record(c, r, angle, mm(FACE), |c| {
        let scale = (pitch / 88.0).min(1.0);
        c.scale_at(Vec2::ZERO, 1.0, scale);
        let white = Color::WHITE;
        if dir == ScratchDir::Any {
            // Two opposing hooked strokes, with a narrow gap down the center.
            for side in [-1.0, 1.0] {
                let tip = vec2(side * 8.5, side * 25.0);
                c.line(tip, vec2(side * 8.5, -side * 25.0), 11.0, white);
                c.line(tip, vec2(side * 34.0, side * 7.0), 11.0, white);
            }
        } else {
            let sign = if dir == ScratchDir::Up { -1.0 } else { 1.0 };
            let tip = vec2(0.0, sign * 27.0);
            let left = vec2(-34.0, -sign * 25.0);
            let right = vec2(34.0, -sign * 25.0);
            c.line(left, tip, 10.0, white);
            c.line(right, tip, 10.0, white);
            c.line(left, right, 10.0, white);
        }
    });
}

/// A scratch follows the same fader changes as the lane underneath it.
pub(super) struct Path {
    pub start: f32,
    pub bends: Vec<(f32, f32)>,
    pub bend: Bend,
}

impl Path {
    fn line(&self, r: f32) -> Line {
        Line { r, bend: self.bend }
    }

    fn at(&self, angle: f32) -> Line {
        self.line(self.radius(angle))
    }

    fn radius(&self, angle: f32) -> f32 {
        self.bends.iter().rev().find(|b| b.0 <= angle).map_or(self.start, |b| b.1)
    }

    // Finish a whole layer before drawing the next. The wide transverse
    // section joins both legs without a chrome seam across the face.
    fn layer(&self, c: &mut Canvas, (near, far): (f32, f32), height: f32, half: f32, round: f32, paint: &Paint) {
        let mut r = self.radius(near - turn(half));
        let mut from = near;
        for &(at, next) in &self.bends {
            if at + turn(half) <= near || at >= far {
                continue;
            }
            let lo = (at - turn(half)).max(near);
            let hi = (at + turn(half)).min(far);
            sector(c, self.line(r), (from, hi), height, half, round, paint);
            sector(
                c,
                self.line((r + next) * 0.5),
                (lo, hi),
                height,
                half + (next - r).abs() * UNIT * 0.5,
                round,
                paint,
            );
            from = lo;
            r = next;
        }
        sector(c, self.line(r), (from, far), height, half, round, paint);
    }
}

/// The raised tile that carries scratch arrows: a colored rim, a chrome edge and a dark face.
fn tile(c: &mut Canvas, path: &Path, (near, far): (f32, f32), skin: Skin) {
    let remaining = (far - near) * ALONG;
    if remaining <= 0.0 {
        return;
    }
    // Once only the bevel remains, let it dissolve into the knob.
    c.scope(|c| {
        c.fade((remaining / STROKE).min(1.0));
        let [rim, chrome, face] = TILE;
        let inset = |half: f32| (near + turn(rim - half), far - turn(rim - half));
        let edge = if skin.line == Color::WHITE && path.bends.is_empty() { 5.0 } else { 0.0 };
        path.layer(
            c,
            (near, far),
            0.0,
            rim,
            26.0,
            &Paint::from(skin.rim).stroke(edge, skin.line).glow(12.0, skin.light),
        );
        for i in 0..4 {
            let k = i as f32 / 3.0;
            path.layer(
                c,
                inset(chrome),
                mm(3.0 + k * 7.0),
                chrome - 2.0 * k,
                22.0,
                &Paint::horizontal(rgb(0xd0d6db), rgb(0x717782))
                    .stroke(if path.bends.is_empty() { 2.0 } else { 0.0 }, rgb(0xffffff).fade(k)),
            );
        }
        let top = inset(face);
        path.layer(c, top, mm(FACE), face, 14.0, &Paint::from(skin.body.scale(0.62)));
        // Light on the middle of the face.
        path.layer(
            c,
            (top.0 + turn(8.0), top.1 - turn(8.0)),
            mm(FACE),
            20.0,
            18.0,
            &Paint::from(skin.body.scale(1.5).fade(0.75)).soft(22.0),
        );
    });
}

/// Keep the rim on the hit line. Only the far end and the unplayed
/// symbols scroll, even when the player is late or misses an arrow.
pub(super) fn scratch(c: &mut Canvas, path: &Path, steps: &[Stroke], skin: Skin) {
    let Some(last) = steps.iter().rposition(|s| !s.hit) else { return };
    if steps[0].dir == ScratchDir::Any {
        return bidirectional(c, path, steps[0].angle, steps[last].end.unwrap(), skin);
    }
    let pad = turn(STROKE + if steps.len() == 1 { 4.0 } else { 12.0 });
    // Keep the arrows locked to the music right up to the contact line.
    // A fixed inset keeps their spacing constant during rapid reversals.
    let contact = camera::PLAY_ANGLE + turn(STROKE);
    let position = |a: f32| a + turn(STROKE);
    let first = if steps[0].end.is_some() { steps[0].angle } else { position(steps[0].angle) };
    let near = (first - pad).max(camera::PLAY_ANGLE);
    let far = steps[last].end.unwrap_or(position(steps[last].angle).max(contact) + pad);
    if far <= near || near > camera::FAR {
        return;
    }
    tile(c, path, (near, far), skin);
    for (i, step) in steps.iter().enumerate().take(last + 1) {
        let a = step.angle;
        let before = if i == 0 { f32::INFINITY } else { a - steps[i - 1].angle };
        let after = steps.get(i + 1).map_or(f32::INFINITY, |s| s.angle - a);
        if !step.hit {
            if let Some(end) = step.end {
                let from = if i == 0 { near } else { (position(a) - pad.min(before * 0.5)).max(near) };
                let to = if i == last { far } else { (end + turn(8.0)).min((end + a + after) * 0.5) };
                slow_arrow(c, path, (from, to), step.dir, skin);
            } else {
                let center = position(a).max(contact);
                let pitch = before.min(after);
                // A late triangle yields to the incoming one before they touch.
                if position(a + after) - center >= pitch.min(turn(88.0)) * 0.75 {
                    mark(c, path.at(center), center, step.dir, pitch * ALONG);
                }
            }
        }
    }
}

/// Print pairs over the *duration* of the whole band, including the time
/// after the last scored motion. Keep the ink moving with the far end.
fn bidirectional(c: &mut Canvas, path: &Path, start: f32, stop: f32, skin: Skin) {
    let near = (start - turn(STROKE)).max(camera::PLAY_ANGLE);
    let far = stop.max(start + turn(STROKE));
    if near > camera::FAR || stop <= camera::PLAY_ANGLE {
        return;
    }
    tile(c, path, (near, far), skin);
    let length = far - start + turn(STROKE);
    let count = (length / turn(110.0)).round().max(1.0) as usize;
    let pitch = length / count as f32;
    let first = ((far - camera::FAR) / pitch).max(0.0) as usize;
    for i in first..count {
        let angle = far - (i as f32 + 0.5) * pitch;
        if angle < near + turn(42.0) {
            break;
        }
        mark(c, path.at(angle), angle, ScratchDir::Any, pitch * ALONG);
    }
}

/// A long hollow arrow, sharing the same bends and backing as adjacent triangles.
fn slow_arrow(c: &mut Canvas, path: &Path, (near, far): (f32, f32), dir: ScratchDir, skin: Skin) {
    if far - near < turn(72.0) {
        return;
    }
    const HEAD: f32 = 62.0;
    let (a, b) = (near + turn(30.0), far - turn(30.0));
    let up = dir != ScratchDir::Down;
    let long = turn(HEAD).min((b - a) * 0.6);
    let (tip, neck) = if up { (b, b - long) } else { (a, a + long) };
    let (white, inside) = (rgb(0xffffff), skin.body.scale(0.72));
    // Once a down arrow reaches the needle, its point is spent. Let the
    // remaining shaft run into the receptor, even as the fader crosses it.
    if !up && near <= camera::PLAY_ANGLE {
        path.layer(c, (a, b), mm(FACE), 19.0, 10.0, &Paint::from(white));
        path.layer(c, (a + turn(9.0), b - turn(9.0)), mm(FACE), 10.0, 5.0, &Paint::from(inside));
        return;
    }
    // White first, then the same shapes a little smaller in the color of the tile.
    let overlap = turn(4.0);
    let shaft = |c: &mut Canvas, half: f32, inset: f32, more: f32, color: Color| {
        let (from, to) = if up { (a + inset, neck + more) } else { (neck - more, b - inset) };
        path.layer(c, (from, to), mm(FACE), half, half * 0.6, &Paint::from(color));
    };
    let head = |c: &mut Canvas, size: Vec2, shift: f32, color: Color| {
        on_record(c, path.at(tip), (tip + neck) / 2.0, mm(FACE), |c| {
            c.rotate_at(Vec2::ZERO, if up { -1.0 } else { 1.0 } * std::f32::consts::FRAC_PI_2);
            let place = Rect::centered(vec2(shift, 0.0), size.x, size.y);
            c.shape(ShapeKind::Triangle, place, 0.0, [0.0; 4], Paint::from(color));
        });
    };
    let full = long * ALONG;
    shaft(c, 19.0, 0.0, 0.0, white);
    head(c, vec2(full, 84.0), 0.0, white);
    if full > 24.0 {
        head(c, vec2(full - 24.0, 50.0), -4.0, inside);
    }
    shaft(c, 10.0, turn(9.0), overlap + turn(9.0), inside);
}

fn zone(c: &mut Canvas, r: Line, angles: (f32, f32), skin: Skin, active: bool, fill: Paint) {
    let glow = if active { 26.0 } else { 15.0 };
    sector(
        c,
        r,
        angles,
        0.0,
        ZONE,
        18.0,
        &fill.stroke(6.0, if active { skin.line.mix(Color::WHITE, 0.6) } else { skin.line }).glow(glow, skin.light),
    );
}

/// A gem with a narrow tube behind it for as long as the button stays down.
pub fn hold(c: &mut Canvas, r: Line, angles: (f32, f32), skin: Skin, active: bool) {
    const HALF: f32 = 36.0;
    let (near, far) = angles;
    if far - near > turn(HALF * 0.5) {
        sector(c, r, angles, 0.0, HALF, 14.0, &Paint::from(rgb(0x8c8c8c)).glow(9.0, skin.light));
        sector(c, r, angles, mm(FOOT), HALF - 1.0, 14.0, &Paint::horizontal(rgb(0xdedede), rgb(0x909090)));
        sector(c, r, angles, mm(FACE - 4.0), HALF - 3.0, 14.0, &Paint::from(skin.body.scale(1.25)));
        sector(
            c,
            r,
            (near, far - turn(5.0)),
            mm(FACE),
            HALF - 9.0,
            12.0,
            &Paint::from(skin.body).stroke(9.0, rgb(0xffffff)),
        );
    }
    if active {
        // The gem glows while held.
        on_record(c, r, near, mm(FACE), |c| {
            c.circle(
                Vec2::ZERO,
                GEM - 14.0,
                Paint::from(skin.line.mix(Color::WHITE, 0.6).fade(0.7)).soft(14.0).glow(26.0, skin.light),
            );
        });
    } else {
        gem(c, r, near, skin);
    }
}

/// A single steady marker for the free zone. The glow follows the platter.
pub fn free_scratch(c: &mut Canvas, r: Line, angles: (f32, f32), skin: Skin, active: bool, lit: f32) {
    if angles.1 <= camera::PLAY_ANGLE {
        return;
    }
    let near = (angles.0 - turn(STROKE + 14.0)).max(camera::PLAY_ANGLE);
    zone(c, r, (near, angles.1), skin, active, dark(skin, lit));
    let pad = turn(STROKE + 4.0);
    let start = (angles.0 - pad).max(camera::PLAY_ANGLE);
    let stop = (start + 2.0 * pad).min(angles.1);
    tile(c, &Path { start: r.r, bends: vec![], bend: r.bend }, (start, stop), skin);
    let pitch = (stop - start) * ALONG - 2.0 * (TILE[0] - TILE[2]);
    if pitch > 0.0 {
        mark(c, r, (start + stop) * 0.5, ScratchDir::Any, pitch);
    }
}

/// Darkens the record inside a zone for free play, down to a hint of the lane's color. `lit` is 1 right after something
/// was played.
fn dark(skin: Skin, lit: f32) -> Paint {
    // The light of the receptor reaches a little way in.
    let near = skin.body.scale(0.09 + 0.24 * lit);
    Paint::vertical(skin.body.scale(0.06).fade(0.92), near.fade(0.92))
}

/// A wide band to play in as one likes, from below the knob to its round end.
fn band(c: &mut Canvas, r: Line, angles: (f32, f32), (half, round): (f32, f32), skin: Skin, lit: f32) {
    sector(c, r, angles, 0.0, half, round, &dark(skin, lit).glow(12.0 + 10.0 * lit, skin.light.fade(0.4 + 0.4 * lit)));
    // The edges are bright lines.
    let line = skin.line.mix(rgb(0xffffff), 0.35 + 0.4 * lit);
    let edge = |half: f32| Paint::from(rgba(0, 0.0)).stroke(half, if half > 5.0 { skin.rim } else { line });
    sector(c, r, angles, mm(2.0), half, round, &edge(8.0));
    sector(c, r, angles, mm(2.0), half - 2.0, round - 2.0, &edge(3.6));
}

/// Where every tap plays a sample.
pub fn freestyle(c: &mut Canvas, r: Line, angles: (f32, f32), skin: Skin, lit: f32) {
    band(c, r, angles, (64.0, 51.0), skin, lit);
}

/// Freestyle channels have a translucent bed, a soft light spreading in
/// from each rail and a narrow white-hot filament down its middle.
pub fn mixing(c: &mut Canvas, lane: Lane, angles: (f32, f32), skin: Skin, lit: f32) {
    let (r, half) = slot(lane);
    let half = half + 7.0;
    let tint = skin.body.mix(skin.line, 0.21).scale(0.20 + 0.16 * lit);
    let bed =
        Paint::from(tint.fade(0.80)).stroke(8.5, skin.light.fade(0.57)).glow(23.0, skin.light.fade(0.39 + 0.23 * lit));
    sector(c, r, angles, 0.0, half, 54.0, &bed);
    let edge = |w, color| Paint::none().stroke(w, color).additive();
    sector(c, r, angles, mm(1.0), half, 54.0, &edge(19.0, skin.light.fade(0.22)).soft(18.0));
    sector(c, r, angles, mm(2.0), half - 1.5, 52.5, &edge(3.9, skin.line.fade(0.88)));
    // Fine grooves pick up just a little light inside the rails.
    for i in 0..12 {
        let x = ((i * 59) % 191) as f32 - 95.0;
        let paint = Paint::from(skin.line.fade(0.012 + (i % 3) as f32 * 0.005)).soft(2.0).additive();
        sector(
            c,
            r + mm(x),
            (angles.0 + turn(26.0), angles.1 - turn(26.0)),
            mm(0.5),
            2.0 + (i % 4) as f32,
            2.0,
            &paint,
        );
    }
    if angles.0 > camera::PLAY_ANGLE {
        on_record(c, r, angles.0, mm(1.5), |c| {
            for i in 0..22 {
                let phase = i as f32 * 4.29 + angles.0 * 83.0;
                let pos = vec2((i * 67 % 176) as f32 - 88.0, (i * 39 % 69) as f32 - 53.0 + 9.0 * phase.sin());
                let light = skin.line.mix(Color::WHITE, 0.56).fade(0.11 + 0.28 * phase.cos().powi(4));
                c.light(pos, 6.0 + (i % 5) as f32, light);
                c.circle(pos, 1.2 + (i % 3) as f32, light);
            }
        });
    }
}

/// A halo over the sliding metal ring. Leave the colored LED readable.
pub fn mix_glow(c: &mut Canvas, r: f32, skin: Skin, lit: f32) {
    on_record(c, r, camera::PLAY_ANGLE, mm(10.0), |c| {
        let line = skin.line.mix(Color::WHITE, 0.55);
        c.light(Vec2::ZERO, 144.0, skin.light.fade(0.15 + 0.30 * lit));
        c.circle(
            Vec2::ZERO,
            55.0,
            Paint::none()
                .stroke(6.0, line.fade(0.40 + 0.52 * lit))
                .glow(28.0, skin.light.fade(0.38 + 0.6 * lit))
                .additive(),
        );
        for i in 0..9 {
            let dir = Vec2::from_angle(-2.24 + i as f32 * 0.17);
            let reach = 128.0 + (i * 37 % 87) as f32;
            let paint = Paint::horizontal(line.fade(0.32 * lit), line.fade(0.0)).soft(7.0).additive();
            c.line(dir * 46.0, dir * reach, 9.0, paint);
        }
    });
}

/// Middle of everywhere a lane can be, and half the width of a band around that.
pub fn slot(lane: Lane) -> (f32, f32) {
    let throw = track::throw(lane);
    (track::radius(lane, FaderPos::Center) + throw / 2.0 / UNIT, throw.abs() / 2.0 + 58.0)
}

/// A paired line when idle, filling with light as its knob slides out.
pub fn stripe(c: &mut Canvas, lane: Lane, angles: (f32, f32), skin: Skin, selected: f32) {
    let r = track::radius(lane, FaderPos::Center) + track::throw(lane) / UNIT;
    let angles = (angles.0 + turn(6.0), angles.1 - turn(6.0));
    if angles.1 <= angles.0 {
        return;
    }
    let fill = skin.line.fade(0.03 + selected * 0.35);
    let paint = Paint::from(fill)
        .stroke(6.4, skin.line.fade(0.135 + selected * 0.25))
        .glow(9.0, skin.light.fade(0.06 + selected * 0.28));
    sector(c, r, angles, mm(1.0), 15.0, 7.0, &paint);
    let sheen = Paint::from(skin.line.fade(0.037 + selected * 0.17)).soft(3.0).additive();
    sector(c, r + mm(7.0), angles, mm(1.5), 4.0, 4.0, &sheen);
}

/// The slot a crossfader knob slides in, or the round seat of the red knob.
///
/// With a `team` color, `lit` tells how strongly its edges glow in it.
pub fn pocket(c: &mut Canvas, lane: Lane, team: Color, lit: f32) {
    let edge = |v: u32| rgb(v).mix(team.mix(Color::WHITE, 0.25), lit);
    let r = track::radius(lane, FaderPos::Center);
    // Negative throw is to the right.
    let reach = -track::throw(lane);
    let capsule = |half: f32| Rect::new(reach.min(0.0) - half, -half, reach.abs() + 2.0 * half, 2.0 * half);
    on_record(c, r, camera::PLAY_ANGLE, 0.0, |c| {
        c.rect(
            capsule(57.0),
            57.0,
            Paint::vertical(rgba(0x0c0c0c, 0.92), rgba(0x2e2e2e, 0.92))
                .stroke(3.6 + 1.6 * lit, edge(0xe4e4e4))
                .glow(15.0 * lit, team.fade(0.85 * lit)),
        );
        if reach == 0.0 {
            return;
        }
        c.scope(|c| {
            c.translate(0.0, 5.0);
            c.rect(capsule(49.0), 49.0, Paint::vertical(rgb(0x101010), rgb(0x303030)).stroke(2.4, edge(0xb2b2b2)));
            c.translate(0.0, 4.0);
            c.rect(capsule(22.0), 22.0, Paint::vertical(rgb(0x050505), rgb(0x161616)).stroke(2.6, edge(0xa0a0a0)));
        });
    });
}

/// The chrome knob. `offset` is how far it has slid, `press` how far it is pushed down. It is red inside
/// when it is on the wrong side.
pub fn knob(c: &mut Canvas, lane: Lane, offset: f32, press: f32, wrong: bool) {
    let r = track::radius(lane, FaderPos::Center) + offset / UNIT;
    let lift = 1.0 - 0.7 * press;
    on_record(c, r, camera::PLAY_ANGLE, 0.0, |c| {
        c.circle(Vec2::ZERO, 53.0, Paint::from(rgb(0x4a4a4a)).stroke(2.0, rgb(0xa8a8a8)).glow(8.0, rgba(0, 0.0)))
    });
    for (h, d, shade) in [(4.0, 53.0, 0x686868), (8.0, 52.0, 0x8e8e8e)] {
        on_record(c, r, camera::PLAY_ANGLE, mm(h * lift), |c| c.circle(Vec2::ZERO, d, rgb(shade)));
    }
    on_record(c, r, camera::PLAY_ANGLE, mm(10.0 * lift), |c| {
        let ring = |d: f32| Rect::centered(Vec2::ZERO, 2.0 * d, 2.0 * d);
        c.shape(ShapeKind::Metal, ring(51.0), 51.0, [0.72, 0.0, 0.0, 0.0], rgb(0xffffff));
        c.shape(ShapeKind::Metal, ring(38.0), 38.0, [0.0; 4], rgb(if wrong { 0xb01008 } else { 0x4a4a4a }));
        c.circle(Vec2::ZERO, 38.0, Paint::none().stroke(2.0, rgba(0, 0.7)));
    });
}

/// The cross on a knob that cannot be used.
pub fn cap(c: &mut Canvas, lane: Lane, offset: f32, shut: f32) {
    let r = track::radius(lane, FaderPos::Center) + offset / UNIT;
    on_record(c, r, camera::PLAY_ANGLE, mm(11.0), |c| {
        c.fade(shut).scale_at(Vec2::ZERO, 1.5 - 0.5 * shut, 1.5 - 0.5 * shut);
        c.circle(Vec2::ZERO, 40.0, Paint::from(rgb(0x121214)).stroke(2.0, rgb(0x050505)));
        for turn in [0.25, -0.25] {
            c.scope(|c| {
                c.rotate_at(Vec2::ZERO, turn * std::f32::consts::PI);
                c.rect(
                    Rect::centered(Vec2::ZERO, 84.0, 15.0),
                    4.0,
                    Paint::vertical(rgb(0xd8d8dc), rgb(0x808088)).stroke(2.0, rgb(0x2a2a2e)),
                );
            });
        }
        c.circle(Vec2::ZERO, 15.0, Paint::vertical(rgb(0x5a5a60), rgb(0x26262a)).stroke(3.0, rgb(0xb8b8be)));
    });
}

/// The light in the middle of a knob, drawn over the lane that ends in it.
pub fn led(c: &mut Canvas, lane: Lane, offset: f32, press: f32, wrong: bool) {
    let r = track::radius(lane, FaderPos::Center) + offset / UNIT;
    let vivid = palette::vivid(if wrong { Lane::Red } else { lane });
    on_record(c, r, camera::PLAY_ANGLE, mm(9.0), |c| {
        c.circle(
            Vec2::ZERO,
            18.5,
            Paint::vertical(vivid.scale(0.35), vivid.scale(0.95))
                .stroke(2.5, vivid.scale(0.6))
                .glow(10.0 + 26.0 * press, vivid.fade(0.5 + 0.5 * press)),
        );
        c.arc(vec2(0.0, 1.0), 16.5, 2.6, 0.34, 0.32, rgba(0xffffff, 0.75));
        c.circle(
            vec2(0.0, -1.5),
            10.5 + 3.0 * press,
            Paint::from(rgb(0xffffff).scale(1.0 + press)).soft(3.0).glow(9.0, vivid),
        );
    });
}
