//! Style of the menus: panels that hang in the street, posters, tape, brush strokes and poster lettering.
//! The editor has flatter versions of them, which stay readable at small sizes.

use crate::app::Cx;
use crate::screens::List;
use crate::street::Spot;
use crate::theme;
use djc_input::{Control, code};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Pattern, Print, Rect, ShapeKind, Vec2, rgb, rgba, vec2};

pub const PINK: Color = rgb(0xd21fa2);
pub const PLUM: Color = rgb(0x7d0f74);
pub const ACID: Color = rgb(0xf0e62a);
pub const PAPER: Color = rgb(0xefe2c6);
pub const INK: Color = rgb(0x0c080b);
/// Text on boards.
pub const CREAM: Color = rgb(0xf1e9dc);
pub const DUST: Color = rgb(0xa3978e);
/// Edges and hollows of flat boards.
pub const LINE: Color = rgb(0x443848);
pub const WELL: Color = rgb(0x0a070b);

/// A repeatable number from 0 to 1.
fn chance(i: u32, salt: u32) -> f32 {
    let x = i.wrapping_mul(0x9e37_79b9).wrapping_add(salt.wrapping_mul(0x85eb_ca6b));
    let x = (x ^ x >> 15).wrapping_mul(0x2c1b_3c6d);
    ((x ^ x >> 12) & 0xffff) as f32 / 65535.0
}

/// Shows the street from a spot, or a plain background if the player turned it off.
pub fn street(cx: &mut Cx, c: &mut Canvas, spot: Spot) {
    if cx.settings.street {
        c.stage = Some(cx.street.at(spot));
        dust(cx, c);
        return;
    }
    let all = c.bounds();
    c.rect(all.grow(4000.0), 0.0, Paint::vertical(rgb(0x1c1020), rgb(0x070508)).pattern(Pattern::Hatch(34.0, 0.012)));
    for (x, y, r, seed, color) in [
        (260.0, 260.0, 620.0, 3.0, 0x2a1030),
        (1700.0, 980.0, 760.0, 8.0, 0x34100f),
        (1240.0, 120.0, 420.0, 5.0, 0x2c1a08),
    ] {
        c.shape(ShapeKind::Splat, Rect::centered(vec2(x, y), r * 2.0, r * 2.0), r, [seed, 0.0, 0.0, 0.0], rgb(color));
    }
}

/// Dust between the camera and the wall.
fn dust(cx: &Cx, c: &mut Canvas) {
    for i in 0..34 {
        let (a, b, d) = (chance(i, 1), chance(i, 2), chance(i, 3));
        let t = cx.clock * (0.010 + 0.022 * d);
        let x = (a + t + 0.02 * (cx.clock * 0.4 + 9.0 * b).sin()).fract() * 2100.0 - 90.0 - cx.street.gaze.x * 40.0 * d;
        let y = (b - t * 0.6 + 0.03 * (cx.clock * 0.3 + 7.0 * a).sin()).rem_euclid(1.0) * 1300.0 - 50.0;
        let shine = 0.5 + 0.5 * (cx.clock * (0.5 + d) + 20.0 * a).sin();
        c.circle(
            vec2(x, y),
            1.0 + 2.6 * d * d,
            Paint::from(rgba(0xffe0b8, 0.05 + 0.20 * shine * d)).soft(1.0 + 2.0 * d),
        );
    }
}

/// How a panel is turned about its middle, and how far it has swung in.
#[derive(Clone, Copy, Debug)]
pub struct Hang {
    pub yaw: f32,
    pub pitch: f32,
    pub near: f32,
    /// From 0, turned away and far off, to 1, in place.
    pub enter: f32,
}

impl Hang {
    pub fn new(yaw: f32, enter: f32) -> Self {
        Self { yaw, pitch: 0.0, near: 0.0, enter }
    }
}

/// Draws on a panel in space that sways slightly. The pointer is mapped onto the panel, so controls on it work.
pub fn hang(cx: &mut Cx, c: &mut Canvas, middle: Vec2, how: Hang, draw: impl FnOnce(&mut Cx, &mut Canvas)) {
    let pointer = cx.desk.pointer;
    c.scope(|c| {
        let seen = c.locate(pointer);
        let t = cx.clock + middle.x * 0.01;
        let away = 1.0 - how.enter;
        let side = how.yaw.signum();
        let yaw = how.yaw + 0.014 * (t * 0.63).sin() - cx.street.gaze.x * 0.030 + away * side * 1.15;
        let pitch = how.pitch + 0.009 * (t * 0.81 + 1.0).sin() + cx.street.gaze.y * 0.020;
        c.fade((how.enter * 2.2).min(1.0));
        c.translate(-side * 260.0 * away, 0.0);
        c.tilt(middle, yaw, pitch, how.near + 5.0 * (t * 0.7).sin() - 700.0 * away);
        cx.desk.pointer = c.within(seen);
        draw(cx, c);
    });
    cx.desk.pointer = pointer;
}

/// Draws something in front of the panel it is on.
pub fn raised(c: &mut Canvas, middle: Vec2, near: f32, draw: impl FnOnce(&mut Canvas)) {
    c.scope(|c| {
        // Along the panel's own axis, which is close to straight ahead.
        let k = 2200.0 / (2200.0 - near);
        c.scale_at(middle, k, k);
        draw(c);
    });
}

/// A black board with a thickness.
pub fn slab(c: &mut Canvas, r: Rect, accent: Color, seed: f32) {
    let m = r.center();
    c.rect(r.grow(6.0).shift(26.0, 34.0), 0.0, Paint::from(rgba(0, 0.72)).soft(46.0));
    // Strokes of paint on the wall behind it.
    for (i, (y, w, h)) in [(r.y + 46.0, 1.10, 120.0), (r.bottom() - 60.0, 1.07, 150.0)].into_iter().enumerate() {
        c.scope(|c| {
            c.rotate_at(m, 0.030 - 0.055 * i as f32);
            stroke(
                c,
                Rect::centered(vec2(m.x, y), r.w * w + 60.0, h),
                seed + 3.0 * i as f32,
                1.0,
                accent.scale(0.95),
                accent.scale(0.55),
            );
        });
    }
    for i in (1..9).rev() {
        raised(c, m, -4.0 * i as f32, |c| c.rect(r, 3.0, if i == 8 { rgb(0x050306) } else { rgb(0x2b232c) }));
    }
    c.rect(
        r,
        3.0,
        Paint::vertical(rgb(0x171219), rgb(0x0a070b)).pattern(Pattern::Hatch(5.0, 0.010)).stroke(2.0, rgb(0x3b303c)),
    );
    c.rect(Rect::new(r.x, r.y, r.w, 3.0), 0.0, rgba(0xffffff, 0.16));
}

/// A flat board, for the many small panels of the editor.
pub fn sheet() -> Paint {
    Paint::vertical(rgb(0x211926), rgb(0x130e16))
}

/// A bar across the whole window, wider than the layout if needed, with paint showing along one edge.
pub fn shelf(c: &mut Canvas, y: f32, h: f32, below: bool) {
    let edge = if below { y + h } else { y };
    // Wide enough that its ends are out of sight.
    stroke(c, Rect::centered(vec2(960.0, edge), 5200.0, 13.0), 7.0, 1.0, rgb(0xe07a10), rgb(0xe07a10));
    let r = Rect::new(-2000.0, y, 5920.0, h);
    c.rect(r, 0.0, sheet().pattern(Pattern::Hatch(5.0, 0.010)).shadow(0.0, 0.0, 12.0, rgba(0, 0.7)));
}

/// The street behind the editor, which stands still and is dim.
pub fn dusk(cx: &mut Cx, c: &mut Canvas, spot: Spot, light: f32) {
    street(cx, c, spot);
    c.rect(c.bounds().grow(4000.0), 0.0, INK.fade(1.0 - light));
}

/// One brush stroke, `drawn` from 0 to 1.
pub fn stroke(c: &mut Canvas, r: Rect, seed: f32, drawn: f32, from: Color, to: Color) {
    if drawn > 0.0 {
        c.shape(ShapeKind::Brush, r, 0.0, [seed, drawn, 1.0, 0.0], Paint::horizontal(from, to));
    }
}

/// Heavy letters with a block shadow.
pub fn letters(c: &mut Canvas, fonts: &mut Fonts, text: &str, at: Vec2, size: f32, align: Align, color: Color) -> f32 {
    for i in (1..=4).rev() {
        c.text(fonts, Face::Poster, text, at + Vec2::splat(size * 0.013 * i as f32), size, align, INK);
    }
    c.text(fonts, Face::Poster, text, at, size, align, color)
}

/// The name of a screen, over the top left corner of its board.
pub fn banner(c: &mut Canvas, fonts: &mut Fonts, text: &str, at: Vec2, k: f32, color: Color) {
    const SIZE: f32 = 88.0;
    let w = fonts.width(Face::Poster, text, SIZE);
    let r = Rect::new(at.x - 46.0, at.y - 92.0, w + 130.0, 128.0);
    raised(c, vec2(at.x + w / 2.0, at.y), 46.0, |c| {
        c.rotate_at(at, -0.028);
        stroke(c, r.shift(9.0, 13.0), 4.0, k, rgba(0, 0.6), rgba(0, 0.6));
        stroke(c, r, 4.0, k, color, color.mix(PLUM, 0.35));
        c.clip(Rect::new(r.x, r.y - 40.0, r.w * k * 1.1, r.h + 80.0));
        letters(c, fonts, text, at, SIZE, Align::Left, Color::WHITE);
    });
}

/// The highlighted row, `since` seconds after it was chosen. The stroke is a little wider than `r`.
pub fn mark(c: &mut Canvas, r: Rect, seed: f32, since: f32) {
    let k = Ease::OutCubic.at(since / 0.20);
    let wide = Rect::new(r.x - 34.0, r.y - 5.0, r.w + 74.0, r.h + 10.0);
    stroke(c, wide.shift(7.0, 9.0), seed, k, rgba(0, 0.55), rgba(0, 0.55));
    stroke(c, wide, seed, k, PINK, PLUM);
}

/// The rows of a list inside a board, the first of which starts at `r`. Each row draws itself, given how much
/// it stands out.
pub fn rows(
    c: &mut Canvas,
    cx: &mut Cx,
    list: &List,
    r: Rect,
    count: usize,
    shown: impl Fn(usize) -> bool,
    mut row: impl FnMut(&mut Canvas, &mut Cx, usize, Rect, f32),
) {
    let place = |i: usize| Rect::new(r.x, r.y + i as f32 * r.h, r.w, r.h - 6.0);
    // The old mark fades out while the new one is painted.
    if list.since < 0.18 && list.left() < count && shown(list.left()) {
        c.scope(|c| {
            c.fade(1.0 - list.since / 0.18);
            mark(c, place(list.left()), list.left() as f32, 9.0);
        });
    }
    if list.index < count && shown(list.index) {
        mark(c, place(list.index), list.index as f32, list.since);
    }
    for i in (0..count).filter(|&i| shown(i)) {
        let (near, at) = (list.near(i), place(i));
        c.scope(|c| {
            c.translate(12.0 * near, 0.0);
            raised(c, vec2(at.x, at.center().y), 60.0 * near, |c| row(c, cx, i, at, near));
        });
    }
}

/// A board with a title, and the street behind it. Content goes from 284 down to 1018 on the canvas, as in the
/// columns of `theme.rs`.
pub fn board(
    cx: &mut Cx,
    c: &mut Canvas,
    spot: Spot,
    (x, w): (f32, f32),
    title: &str,
    yaw: f32,
    t: &Timeline,
    draw: impl FnOnce(&mut Cx, &mut Canvas),
) {
    street(cx, c, spot);
    let r = Rect::new(x, 196.0, w, 834.0);
    let (color, seed) = accent(spot);
    hang(cx, c, r.center(), Hang::new(yaw, t.ease(0.0, 0.55, Ease::OutQuint)), |cx, c| {
        slab(c, r, color, seed);
        draw(cx, c);
        banner(c, &mut cx.fonts, title, vec2(x + 34.0, 226.0), t.ease(0.18, 0.32, Ease::OutCubic), color);
    });
}

/// Along the right edge of a view of something `length` high. Nothing if all of it fits.
pub fn scrollbar(c: &mut Canvas, view: Rect, length: f32, scroll: f32) {
    let most = length - view.h;
    if most > 0.0 {
        let track = Rect::new(view.right() - 6.0, view.y + 6.0, 5.0, view.h - 12.0);
        let h = track.h * view.h / length;
        c.rect(track, 2.0, rgba(0xffffff, 0.07));
        c.rect(Rect::new(track.x, track.y + (track.h - h) * scroll / most, track.w, h), 2.0, rgb(0x8a8a8a));
    }
}

/// A number with fixed digit widths, so it does not jump while counting. It ends at `at`.
pub fn tally(c: &mut Canvas, fonts: &mut Fonts, text: &str, at: Vec2, size: f32, color: Color) {
    let digit = fonts.width(Face::Poster, "0", size);
    let mut x = at.x;
    for ch in text.chars().rev() {
        let mut buffer = [0; 4];
        let ch = &*ch.encode_utf8(&mut buffer);
        let w = if ch == "," { fonts.width(Face::Poster, ch, size) } else { digit };
        letters(c, fonts, ch, vec2(x - w / 2.0, at.y), size, Align::Center, color);
        x -= w;
    }
}

/// A star cut out of bright paper with a white edge.
pub fn sticker(c: &mut Canvas, at: Vec2, size: f32, white: f32) {
    c.star(at + vec2(5.0, 9.0), size * 1.20, Paint::from(rgba(0, 0.6)).soft(9.0));
    c.star(at, size * 1.20, rgb(0xfff8ea));
    c.star(at, size, Paint::vertical(ACID, rgb(0xf07a12)).stroke(size * 0.055, INK));
    if white > 0.0 {
        c.star(at, size * 1.20, Color::WHITE.fade(white));
    }
}

/// Words on a brush stroke.
pub fn stamp(c: &mut Canvas, fonts: &mut Fonts, text: &str, middle: Vec2, size: f32, seed: f32) {
    let w = fonts.width(Face::Poster, text, size);
    let r = Rect::centered(middle, w + size * 2.8, size * 1.65);
    stroke(c, r.shift(6.0, 8.0), seed, 1.0, rgba(0, 0.6), rgba(0, 0.6));
    stroke(c, r, seed, 1.0, ACID, rgb(0xf2b01a));
    c.text(fonts, Face::Poster, text, middle + vec2(0.0, size * 0.36), size, Align::Center, INK);
}

pub fn accent(spot: Spot) -> (Color, f32) {
    match spot {
        Spot::Settings => (rgb(0x12857f), 11.0),
        Spot::Scores | Spot::Edit => (rgb(0xe07a10), 7.0),
        Spot::Songs => (rgb(0xc92a17), 5.0),
        _ => (PINK, 2.0),
    }
}

/// Stand for the keys that the player put these buttons on.
pub const BLUE_KEY: &str = "blue";
pub const EUPHORIA_KEY: &str = "euphoria";

/// What the buttons do, on a strip of black along the bottom.
pub fn hints(cx: &mut Cx, c: &mut Canvas, list: &[(&str, Color, &str)]) {
    let from = c.vertices.len();
    let own = |of| cx.settings.input.bindings.in_menus(of).map(code::name).unwrap_or_default();
    let (blue, euphoria) = (own(Control::Blue), own(Control::Euphoria));
    let list = list.iter().map(|&(text, color, key)| match key {
        BLUE_KEY => (text, color, &*blue),
        EUPHORIA_KEY => (text, color, &*euphoria),
        _ => (text, color, key),
    });
    let list: Vec<_> = list.collect();
    let start = theme::hints(c, &mut cx.fonts, cx.controller.is_some(), &list);
    // Its length is only known now, but it has to lie underneath.
    c.beneath(from, |c| {
        stroke(
            c,
            Rect::new(start - 60.0, 1057.0 - 43.0, 1790.0 - start, 86.0),
            31.0,
            1.0,
            rgba(0x0c080b, 0.92),
            rgba(0x0c080b, 0.86),
        )
    });
}

fn tape(c: &mut Canvas, at: Vec2, angle: f32, w: f32) {
    c.scope(|c| {
        c.rotate_at(at, angle);
        let r = Rect::centered(at, w, w * 0.30);
        c.rect(r.shift(2.0, 4.0), 0.0, Paint::from(rgba(0, 0.35)).soft(6.0));
        c.rect(r, 0.0, Paint::vertical(rgba(0xe8dcb4, 0.86), rgba(0xcdbd8c, 0.80)).pattern(Pattern::Hatch(7.0, 0.03)));
    });
}

/// A poster on a thick board, in three layers: its back, a figure that stands out of it, and its name.
/// `light` dims it. Below 0.95 only the back is drawn.
pub fn poster(cx: &mut Cx, c: &mut Canvas, i: usize, name: &str, r: Rect, light: f32) {
    let m = r.center();
    let shade = |v: Color| v.scale(light);
    c.rect(r.shift(24.0, 34.0), 0.0, Paint::from(rgba(0, 0.70)).soft(40.0));
    for k in (1..10).rev() {
        raised(c, m, -4.0 * k as f32, |c| c.rect(r, 2.0, shade(rgb(if k % 3 == 0 { 0x6d5c43 } else { 0xb09a72 }))));
    }
    c.print(Print::Back(i as u8), r, false, shade(Color::WHITE));
    if light < 0.95 {
        return;
    }
    // Light that slides over the paper.
    let t = cx.clock * 0.35;
    c.scope(|c| {
        c.clip(r);
        c.rotate_at(m, 0.5);
        let x = m.x + r.w * 1.3 * (t.fract() * 2.0 - 1.0);
        c.rect(
            Rect::centered(vec2(x, m.y), 90.0, r.h * 2.0),
            0.0,
            Paint::from(rgba(0xffffff, 0.07)).soft(60.0).additive(),
        );
    });
    let float = 4.0 * (cx.clock * 1.1).sin();
    let front = Rect::centered(m + vec2(0.0, -r.h * 0.015), r.w * 1.10, r.h * 1.10);
    c.print(Print::Front(i as u8), front.shift(16.0, 24.0), true, Paint::from(rgba(0, 0.55)).soft(9.0));
    raised(c, m, 70.0 + 10.0 * float, |c| {
        let kick = 1.0 + 0.018 * cx.street.beat();
        c.scale_at(m, kick, kick).rotate_at(m, 0.008 * (cx.clock * 0.9).sin());
        c.print(Print::Front(i as u8), front, false, Color::WHITE);
    });
    raised(c, m, 130.0, |c| {
        let size = (r.w * 0.80 / cx.fonts.width(Face::Poster, name, 1.0).max(0.1)).min(r.h * 0.135);
        letters(c, &mut cx.fonts, name, vec2(m.x, r.y + r.h * 0.880 + size * 0.36), size, Align::Center, ACID);
    });
    for (x, a) in [(r.x + 26.0, -0.72), (r.right() - 26.0, 0.66)] {
        tape(c, vec2(x, r.y + 20.0), a, 128.0);
    }
}

/// The sleeve of a song, generated from its id, and its record on the way out, turned by an angle. Without a song
/// it is blank, with a cross.
pub fn sleeve(c: &mut Canvas, r: Rect, song: Option<&str>, out: f32, turn: f32, label: Color) {
    theme::record(c, r.center() + vec2(r.w * (0.10 + 0.48 * out), 0.0), r.w * 0.473, turn, 1.0, label);
    c.rect(r.shift(10.0, 16.0), 0.0, Paint::from(rgba(0, 0.6)).soft(26.0));
    for i in (1..4).rev() {
        c.rect(r.shift(1.5 * i as f32, 1.5 * i as f32), 1.0, rgb(0xb8ab90));
    }
    if let Some(id) = song {
        let seed = id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 997;
        c.shape(ShapeKind::Sleeve, r, 0.0, [seed as f32, 0.0, 0.0, 0.0], Color::WHITE);
        return;
    }
    c.rect(r, 1.0, Paint::vertical(rgb(0xe8dcc2), rgb(0xcfc0a0)));
    let bar = Rect::centered(r.center(), r.w * 0.53, r.w * 0.145);
    stroke(c, bar, 3.0, 1.0, PINK, PLUM);
    c.scope(|c| {
        c.rotate_at(r.center(), std::f32::consts::FRAC_PI_2);
        stroke(c, bar, 8.0, 1.0, PINK, PLUM);
    });
}

/// The logo as a solid block.
pub fn logo(c: &mut Canvas, middle: Vec2, w: f32, deep: f32) {
    let r = Rect::centered(middle, w, w / 2.0);
    c.print(Print::Logo, r.shift(w * 0.030, w * 0.045), true, Paint::from(rgba(0, 0.75)).soft(14.0));
    const LAYERS: usize = 14;
    for i in (1..=LAYERS).rev() {
        let k = i as f32 / LAYERS as f32;
        raised(c, middle, -deep * k, |c| c.print(Print::Logo, r, true, PLUM.mix(rgb(0x1a0518), k * 0.9)));
    }
    c.print(Print::Logo, r, false, Color::WHITE);
}

/// Drops that fly off when something lands. `t` is seconds since then.
pub fn splash(c: &mut Canvas, at: Vec2, size: Vec2, t: f32, seed: u32) {
    if !(0.0..0.6).contains(&t) {
        return;
    }
    let colors = [PINK, ACID, PAPER, rgb(0xe0600c)];
    for i in 0..46 {
        let (a, b, d) = (chance(i, seed), chance(i, seed + 1), chance(i, seed + 2));
        let turn = (i as f32 + a) / 46.0 * std::f32::consts::TAU;
        let out = vec2(turn.cos(), turn.sin());
        let far = (0.35 + 0.65 * b) * (1.0 - (-t * 9.0).exp());
        let p = at + out * size * 0.5 + out * far * 260.0 + vec2(0.0, 900.0 * t * t * d);
        let r = (2.5 + 13.0 * d * d) * (1.0 - t / 0.6);
        // Fast drops are stretched along their direction.
        let tail = out * (90.0 * b * (-t * 9.0).exp());
        c.line(p - tail, p, r.max(0.5), colors[i as usize % 4]);
    }
}

/// The loading screen without its record, at twice its size. See `loading.rs`.
pub fn loading(c: &mut Canvas, fonts: &mut Fonts, full: bool) {
    c.clip(Rect::new(0.0, 0.0, 1040.0, 360.0));
    c.rect(Rect::new(0.0, 0.0, 1040.0, 360.0), 0.0, INK);
    c.scope(|c| {
        c.rotate_at(vec2(170.0, 200.0), -0.10);
        stroke(c, Rect::new(-10.0, 110.0, 430.0, 170.0), 6.0, 1.0, PLUM.mix(INK, 0.25), INK);
    });
    c.text(fonts, Face::Poster, "LOADING", vec2(344.0, 200.0), 30.0, Align::Left, PAPER);
    let bar = Rect::new(326.0, 214.0, 560.0, 30.0);
    let dark = rgb(0x2b2029);
    let (from, to) = if full { (PLUM, PINK) } else { (dark, dark) };
    stroke(c, bar, 13.0, 1.0, from, to);
}
