//! Notes and receptors: stacks of flat shapes at rising heights, which the camera turns into solids.

use super::camera::{self, UNIT};
use super::draw::{ALONG, on_record, sector};
use super::palette;
use super::track;
use djc_core::{FaderPos, Lane, ScratchDir};
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Rect, ShapeKind, Vec2, icon, rgb, rgba, vec2};

/// Radius of a gem's foot.
const GEM: f32 = 53.0;
/// Half the width of a scratch tile: its colored rim, its chrome edge and its face.
const TILE: [f32; 3] = [66.0, 59.0, 48.0];
/// Half the width of the channel of a scratch zone.
const ZONE: f32 = 68.0;
/// Heights of the chrome foot and of the face of every note.
const FOOT: f32 = 6.0;
const FACE: f32 = 14.0;
/// Strokes further apart than this get a tile each, inside a channel, instead of one long tile.
const APART: f32 = 185.0;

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

pub fn gem(c: &mut Canvas, r: f32, angle: f32, skin: Skin) {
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

fn printed() -> Paint {
    Paint::from(rgb(0xffffff)).shadow(1.0, 4.0, 5.0, rgba(0, 0.55))
}

fn icon_at(c: &mut Canvas, fonts: &mut Fonts, r: f32, angle: f32, paint: Paint) {
    const SIZE: f32 = 70.0;
    on_record(c, r, angle, mm(FACE), |c| {
        c.scale_at(Vec2::ZERO, 1.25, 1.0);
        c.text(fonts, Face::Digits, &icon::SCRATCH.to_string(), vec2(0.0, SIZE * 0.5), SIZE, Align::Center, paint);
    });
}

/// The sign of a stroke: arrows both ways, or a hollow triangle that points one way.
fn sign_at(c: &mut Canvas, fonts: &mut Fonts, r: f32, angle: f32, dir: ScratchDir) {
    let quarter = std::f32::consts::FRAC_PI_2;
    let turned = match dir {
        ScratchDir::Any => return icon_at(c, fonts, r, angle, printed()),
        ScratchDir::Up => -quarter,
        ScratchDir::Down => quarter,
    };
    on_record(c, r, angle, mm(FACE), |c| {
        c.rotate_at(Vec2::ZERO, turned);
        let line = Paint::none().stroke(9.0, rgb(0xffffff));
        c.shape(ShapeKind::Triangle, Rect::centered(Vec2::ZERO, 62.0, 78.0), 0.0, [0.0; 4], line);
    });
}

/// The raised tile that carries scratch arrows: a colored rim, a chrome edge and a dark face.
fn tile(c: &mut Canvas, r: f32, (near, far): (f32, f32), skin: Skin) {
    let [rim, chrome, face] = TILE;
    let inset = |half: f32| (near + turn(rim - half), far - turn(rim - half));
    let edge = if skin.line == Color::WHITE { 5.0 } else { 0.0 };
    sector(c, r, (near, far), 0.0, rim, 26.0, &Paint::from(skin.rim).stroke(edge, skin.line).glow(12.0, skin.light));
    for i in 0..4 {
        let k = i as f32 / 3.0;
        sector(
            c,
            r,
            inset(chrome),
            mm(3.0 + k * 7.0),
            chrome - 2.0 * k,
            22.0,
            &Paint::horizontal(rgb(0xd8d8d8), rgb(0x8c8c8c)).stroke(3.0, rgb(0xffffff).fade(k)),
        );
    }
    let top = inset(face);
    sector(c, r, top, mm(FACE), face, 14.0, &Paint::from(skin.body.scale(0.62)));
    // Light on the middle of the face.
    sector(
        c,
        r,
        (top.0 + turn(8.0), top.1 - turn(8.0)),
        mm(FACE),
        20.0,
        18.0,
        &Paint::from(skin.body.scale(1.5).fade(0.75)).soft(22.0),
    );
}

/// A scratch with one arrow pair for every step still to come.
pub fn scratch(c: &mut Canvas, fonts: &mut Fonts, r: f32, steps: &[f32], dir: ScratchDir, skin: Skin, active: bool) {
    let (Some(&first), Some(&last)) = (steps.first(), steps.last()) else { return };
    let end = turn(52.0);
    let seen = steps.iter().copied().filter(|&a| (camera::NEAR - 0.03..camera::FAR).contains(&a));
    // While played, it slides under the light of the receptor.
    let passed = |a: f32| active && a < camera::PLAY_ANGLE;
    let near = |a: f32| if active { a.max(camera::PLAY_ANGLE - turn(44.0)) } else { a };
    let apart = steps.len() == 1 || (steps[1] - steps[0]) * ALONG > APART;
    if apart && steps.len() > 1 {
        channel(c, r, (near(first - turn(TILE[0] + 12.0)), last + turn(TILE[0] + 12.0)), skin, active);
    }
    if !apart {
        tile(c, r, (near(first - end), last + end), skin);
    }
    for a in seen.filter(|&a| !passed(a)) {
        if apart {
            tile(c, r, (a - end, a + end), skin);
        }
        sign_at(c, fonts, r, a, dir);
    }
}

/// A slow scratch: a tile with one hollow arrow along its whole length.
pub fn slow_scratch(c: &mut Canvas, r: f32, (start, stop): (f32, f32), dir: ScratchDir, skin: Skin, active: bool) {
    let end = turn(52.0);
    let near = if active { camera::PLAY_ANGLE - turn(44.0) } else { start - end };
    let far = stop.max(near + 2.0 * end);
    tile(c, r, (near, far), skin);
    const HEAD: f32 = 62.0;
    let (a, b) = (near + turn(30.0), far - turn(30.0));
    let up = dir != ScratchDir::Down;
    let long = turn(HEAD).min((b - a) * 0.6);
    let (tip, neck) = if up { (b, b - long) } else { (a, a + long) };
    let (white, inside) = (rgb(0xffffff), skin.body.scale(0.72));
    // White first, then the same shapes a little smaller in the color of the tile.
    let overlap = turn(4.0);
    let shaft = |c: &mut Canvas, half: f32, inset: f32, more: f32, color: Color| {
        let (from, to) = if up { (a + inset, neck + more) } else { (neck - more, b - inset) };
        sector(c, r, (from, to), mm(FACE), half, half * 0.6, &Paint::from(color));
    };
    let head = |c: &mut Canvas, size: Vec2, shift: f32, color: Color| {
        on_record(c, r, (tip + neck) / 2.0, mm(FACE), |c| {
            c.rotate_at(Vec2::ZERO, if up { -1.0 } else { 1.0 } * std::f32::consts::FRAC_PI_2);
            let place = Rect::centered(vec2(shift, 0.0), size.x, size.y);
            c.shape(ShapeKind::Triangle, place, 0.0, [0.0; 4], Paint::from(color));
        });
    };
    let full = long * ALONG;
    shaft(c, 19.0, 0.0, 0.0, white);
    head(c, vec2(full, 84.0), 0.0, white);
    head(c, vec2(full - 24.0, 50.0), -4.0, inside);
    shaft(c, 10.0, turn(9.0), overlap + turn(9.0), inside);
}

/// The outlined channel of a scratch.
fn channel(c: &mut Canvas, r: f32, angles: (f32, f32), skin: Skin, active: bool) {
    // The light of the receptor reaches a little way in.
    let fill = if active {
        Paint::vertical(skin.body.scale(0.4).fade(0.6), skin.body.scale(0.85).fade(0.6))
    } else {
        Paint::from(skin.body.scale(0.5).fade(0.55))
    };
    zone(c, r, angles, skin, active, fill);
}

fn zone(c: &mut Canvas, r: f32, angles: (f32, f32), skin: Skin, active: bool, fill: Paint) {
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
pub fn hold(c: &mut Canvas, r: f32, angles: (f32, f32), skin: Skin, active: bool) {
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

/// A zone to scratch in freely. While it is played, `shake` moves the tile that waits on the receptor.
pub fn free_scratch(
    c: &mut Canvas,
    fonts: &mut Fonts,
    r: f32,
    angles: (f32, f32),
    skin: Skin,
    active: bool,
    shake: [Vec2; 3],
) {
    let end = turn(52.0);
    let near = if active { camera::NEAR - 0.02 } else { angles.0 - end - turn(14.0) };
    zone(c, r, (near, angles.1), skin, active, dark(skin, if active { 0.4 } else { 0.0 }));
    let a = angles.0;
    if !active {
        tile(c, r, (a - end, a + end), skin);
        return icon_at(c, fonts, r, a, printed());
    }
    sector(
        c,
        r,
        (a - end, a + end),
        mm(FOOT),
        TILE[1],
        20.0,
        &Paint::from(rgba(0xffffff, 0.10)).stroke(3.0, rgba(0xffffff, 0.75)),
    );
    for (i, s) in shake.into_iter().enumerate() {
        icon_at(c, fonts, r - mm(s.x), a + turn(s.y), Paint::from(rgb(0xffffff).fade(1.0 - 0.25 * i as f32)));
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
fn band(c: &mut Canvas, r: f32, angles: (f32, f32), (half, round): (f32, f32), skin: Skin, lit: f32) {
    sector(c, r, angles, 0.0, half, round, &dark(skin, lit).glow(12.0 + 10.0 * lit, skin.light.fade(0.4 + 0.4 * lit)));
    // The edges are bright lines.
    let line = skin.line.mix(rgb(0xffffff), 0.35 + 0.4 * lit);
    let edge = |half: f32| Paint::from(rgba(0, 0.0)).stroke(half, if half > 5.0 { skin.rim } else { line });
    sector(c, r, angles, mm(2.0), half, round, &edge(8.0));
    sector(c, r, angles, mm(2.0), half - 2.0, round - 2.0, &edge(3.6));
}

/// Where every tap plays a sample.
pub fn freestyle(c: &mut Canvas, r: f32, angles: (f32, f32), skin: Skin, lit: f32) {
    band(c, r, angles, (64.0, 51.0), skin, lit);
}

/// Where the crossfader is free: one of two bands, as wide as the slot of its knob.
pub fn mixing(c: &mut Canvas, lane: Lane, angles: (f32, f32), skin: Skin, lit: f32) {
    let (r, half) = slot(lane);
    band(c, r, angles, (half, 40.0), skin, lit);
}

/// Middle of everywhere a lane can be, and half the width of a band around that.
pub fn slot(lane: Lane) -> (f32, f32) {
    let throw = track::throw(lane);
    (track::radius(lane, FaderPos::Center) + throw / 2.0 / UNIT, throw.abs() / 2.0 + 58.0)
}

/// A faint stripe where the crossfader should be pushed out.
pub fn stripe(c: &mut Canvas, lane: Lane, angles: (f32, f32), skin: Skin) {
    let r = track::radius(lane, FaderPos::Center) + track::throw(lane) / UNIT;
    // A gap to the next one.
    let angles = (angles.0 + turn(5.0), angles.1 - turn(5.0));
    if angles.1 > angles.0 {
        let paint =
            Paint::from(skin.line.fade(0.30)).stroke(2.0, skin.line.fade(0.42)).glow(7.0, skin.light.fade(0.22));
        sector(c, r, angles, mm(1.0), 17.0, 7.0, &paint);
    }
}

/// The slot a crossfader knob slides in, or the round seat of the red knob.
pub fn pocket(c: &mut Canvas, lane: Lane) {
    let r = track::radius(lane, FaderPos::Center);
    // Negative throw is to the right.
    let reach = -track::throw(lane);
    let capsule = |half: f32| Rect::new(reach.min(0.0) - half, -half, reach.abs() + 2.0 * half, 2.0 * half);
    on_record(c, r, camera::PLAY_ANGLE, 0.0, |c| {
        c.rect(
            capsule(57.0),
            57.0,
            Paint::vertical(rgba(0x0c0c0c, 0.92), rgba(0x2e2e2e, 0.92)).stroke(3.6, rgb(0xe4e4e4)),
        );
        if reach == 0.0 {
            return;
        }
        c.scope(|c| {
            c.translate(0.0, 5.0);
            c.rect(capsule(49.0), 49.0, Paint::vertical(rgb(0x101010), rgb(0x303030)).stroke(2.4, rgb(0xb2b2b2)));
            c.translate(0.0, 4.0);
            c.rect(capsule(22.0), 22.0, Paint::vertical(rgb(0x050505), rgb(0x161616)).stroke(2.6, rgb(0xa0a0a0)));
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
