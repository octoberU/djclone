//! How the mixer, the keyboard, the mouse and the cables look: like the turntable on the posters.

use super::*;
use crate::street::Spot;
use djc_ui::{Align, Cursor, Face, Id, Paint, ShapeKind, rgba};

/// The keys from the lowest to the highest.
#[derive(Clone, Copy, PartialEq)]
enum Layer {
    /// Without a cable.
    Free,
    /// With one that is faded.
    Faint,
    Clear,
}

/// From the socket to where the cable leaves the plug.
pub const GRIP: f32 = 30.0;
/// The middle of the controls, the baseline of their names, and the middle of the names of their keys.
const ART: f32 = MIXER.y + 122.0;
const NAME: f32 = MIXER.y + 238.0;
const TAG: f32 = MIXER.y + 270.0;
const BODY: (Color, Color) = (rgb(0x57525f), rgb(0x3c3744));
const TRIM: Color = rgb(0xc9bfd6);

/// A box as on the posters: thick, with an outline of ink and a line along its edge.
fn case(c: &mut Canvas, r: Rect, radius: f32, deep: f32) {
    c.rect(r.grow(8.0).shift(14.0, deep + 26.0), radius, Paint::from(rgba(0, 0.65)).soft(34.0));
    c.rect(Rect::new(r.x - 8.0, r.y - 8.0, r.w + 16.0, r.h + 16.0 + deep), radius + 8.0, look::INK);
    c.rect(Rect::new(r.x, r.y + deep, r.w, r.h), radius, rgb(0x211c26));
    c.rect(r, radius, Paint::vertical(BODY.0, BODY.1));
    c.rect(r.grow(-9.0), (radius - 7.0).max(2.0), Paint::none().stroke(3.0, TRIM.fade(0.75)));
}

/// Dots that get smaller away from a corner.
fn halftone(c: &mut Canvas, corner: Vec2, step: Vec2, (columns, rows): (i32, i32)) {
    for y in 0..rows {
        for x in 0..columns {
            let k = 1.0 - (x as f32 / columns as f32).hypot(y as f32 / rows as f32);
            let shift = if y % 2 == 0 { 0.0 } else { 0.5 };
            if k > 0.05 {
                c.circle(corner + vec2(x as f32 + shift, y as f32) * step, 5.5 * k.sqrt(), look::INK.fade(0.30));
            }
        }
    }
}

/// Black or white, whichever can be read on a color.
fn on(color: Color) -> Color {
    let [r, g, b, _] = color.array();
    if 0.30 * r + 0.59 * g + 0.11 * b > 0.32 { look::INK } else { Color::WHITE }
}

fn triangle(c: &mut Canvas, at: Vec2, angle: f32, size: Vec2, paint: Color) {
    c.scope(|c| {
        c.rotate_at(at, angle);
        c.shape(ShapeKind::Triangle, Rect::centered(at, size.x, size.y), 2.0, [0.0; 4], paint);
    });
}

const UP: f32 = -TAU / 4.0;

/// The middle of two controls that belong together.
fn between(a: Control, b: Control) -> f32 {
    (JACKS[place(a)] + JACKS[place(b)]) / 2.0
}

impl Patch {
    /// The middle of the picture of a control.
    pub(super) fn art(&self, who: usize) -> Vec2 {
        vec2(JACKS[who], ART + self.away().0)
    }

    pub(super) fn draw_all(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::dusk(cx, c, Spot::Settings, 0.62);
        look::hang(cx, c, vec2(960.0, 600.0), look::Hang::new(0.0, 1.0), |cx, c| {
            self.pointer = cx.desk.pointer;
            self.touch(cx);
            let (up, low) = self.away();
            let (accent, _) = look::accent(Spot::Settings);
            for (r, seed) in [
                (Rect::new(20.0, 250.0 + up, 1900.0, 230.0), 11.0),
                (Rect::new(36.0, 860.0 + low, 1260.0, 190.0), 17.0),
            ] {
                look::stroke(c, r, seed, 1.0, accent.scale(0.95), accent.scale(0.5));
            }
            c.scope(|c| {
                c.translate(0.0, low);
                self.draw_keys(cx, c, Layer::Free);
                self.draw_pad(cx, c);
                self.draw_choices(cx, c);
            });
            c.scope(|c| {
                c.translate(0.0, up);
                self.draw_mixer(cx, c);
            });
            self.draw_cables(cx, c, false);
            // The section that stands out covers the others, and its keys are on top of its cables.
            c.scope(|c| {
                c.translate(0.0, low);
                self.draw_keys(cx, c, Layer::Faint);
            });
            self.draw_cables(cx, c, true);
            c.scope(|c| {
                c.translate(0.0, low);
                self.draw_keys(cx, c, Layer::Clear);
            });
            self.draw_plugs(c);
            for (i, w) in self.drops.iter().enumerate() {
                look::splash(c, w.at, vec2(30.0, 30.0), w.t, 3 + i as u32 * 7);
            }
            if let Some(ask) = self.ask {
                let k = Ease::OutBack.at(ask.since / 0.22);
                // Above the control, but beside the title.
                let at = vec2(JACKS[ask.who].max(800.0), 122.0);
                c.scope(|c| {
                    c.scale_at(at, k, k).rotate_at(at, -0.03 + 0.012 * (cx.clock * 5.0).sin());
                    look::stamp(c, &mut cx.fonts, "PRESS A KEY", at, 54.0, 9.0);
                });
            }
            look::banner(
                c,
                &mut cx.fonts,
                "CONTROLS",
                vec2(136.0, 152.0),
                self.t.ease(0.18, 0.32, Ease::OutCubic),
                accent,
            );
        });
        let escape = self.ask.is_none_or(|a| cx.controller.is_some() || Control::ALL[a.who] != Control::Pause);
        let mut hints = vec![];
        match self.focus {
            _ if self.ask.is_some() => {}
            Focus::Control(_) => hints.push(("CHANGE", theme::GREEN, "Enter")),
            Focus::Choice(i) if Choice::ALL[i] == Choice::Reset => hints.push(("SELECT", theme::GREEN, "Enter")),
            Focus::Choice(_) => {}
        }
        if escape {
            hints.push((if self.ask.is_some() { "CANCEL" } else { "BACK" }, theme::RED, "Esc"));
        }
        look::hints(cx, c, &hints);
    }

    /// Only keyboard and mouse, small in a corner. For films.
    pub fn draw_small(&self, cx: &mut Cx, c: &mut Canvas) {
        c.scope(|c| {
            c.translate(-14.0, 718.0).scale_at(Vec2::ZERO, 0.42, 0.42);
            for layer in [Layer::Free, Layer::Faint, Layer::Clear] {
                self.draw_keys(cx, c, layer);
            }
            self.draw_pad(cx, c);
        });
    }

    /// Only the keys of the left hand, in a box with this corner. For films.
    pub fn draw_hand(&mut self, cx: &mut Cx, c: &mut Canvas, at: Vec2) {
        // Only what is pressed moves.
        self.waves.clear();
        c.scope(|c| {
            let hand = Rect::new(at.x, at.y, 480.0, 380.0);
            c.clip(hand);
            c.rect(hand, 0.0, rgb(0x211c26));
            // From Q to F, and the space bar.
            c.translate(at.x - 265.0, at.y - 1030.0).scale_at(Vec2::ZERO, 1.3, 1.3);
            for layer in [Layer::Free, Layer::Faint, Layer::Clear] {
                self.draw_keys(cx, c, layer);
            }
        });
    }

    /// The pointer pulls cables around and changes the choices.
    fn touch(&mut self, cx: &mut Cx) {
        let all = Rect::new(0.0, 0.0, 1920.0, 1200.0);
        let at = self.pointer;
        if let Some(ask) = self.ask {
            if matches!(self.cables[ask.who].plug, Plug::Pulled) {
                cx.desk.cursor = Cursor::Hand;
                if !cx.desk.touch(Id::new("cable"), all).held {
                    let old = cx.settings.input.code(Control::ALL[ask.who]);
                    match self.key_at(at).filter(|&c| Some(c) != old) {
                        Some(code) => self.put(cx, ask.who, code),
                        None => self.cables[ask.who].plug = Plug::Loose,
                    }
                }
            }
            return;
        }
        if self.spent.is_some() {
            return;
        }
        let key = self.key_at(at);
        let bound = key.and_then(|k| cx.settings.input.control(k));
        let who = Control::ALL.iter().position(|c| Some(*c) == bound).or(self.control_at(at));
        let row = (0..Choice::ALL.len()).find(|&i| Self::row(i).contains(at));
        if who.is_none() && row.is_none() {
            return;
        }
        let touch = cx.desk.touch(Id::new("cable"), all);
        if !touch.hover {
            return;
        }
        cx.desk.cursor = Cursor::Hand;
        let to = row.map(Focus::Choice).or(who.map(Focus::Control));
        if let Some(to) = to.filter(|_| cx.desk.still == 0.0 || touch.started) {
            self.select(cx, to);
        }
        if let (Some(who), true) = (who, touch.started) {
            self.begin(cx, who, true);
        } else if let (Some(i), true) = (row, touch.clicked) {
            let r = Self::row(i);
            match Choice::ALL[i] {
                Choice::Reset => self.reset(cx),
                choice if at.x < r.center().x + 30.0 => self.adjust(cx, choice, -1.0),
                choice => self.adjust(cx, choice, 1.0),
            }
        }
    }

    pub(super) fn focused(&self, who: usize) -> bool {
        match self.ask {
            Some(ask) => ask.who == who,
            None => self.focus == Focus::Control(who),
        }
    }

    fn draw_mixer(&self, cx: &mut Cx, c: &mut Canvas) {
        case(c, MIXER, 30.0, 26.0);
        c.scope(|c| {
            c.clip(MIXER.grow(-14.0));
            halftone(c, vec2(MIXER.right() - 20.0, MIXER.bottom() - 20.0), vec2(-16.0, -14.0), (34, 16));
        });
        if let Focus::Control(who) = self.focus {
            let at = vec2(JACKS[who], TAG);
            look::mark(c, Rect::centered(at, 78.0, 44.0), who as f32, self.since);
        }
        for (name, x) in [
            ("PAUSE", JACKS[place(Control::Pause)]),
            ("CROSSFADE", between(Control::FaderLeft, Control::FaderRight)),
            ("EFFECTS", between(Control::EffectsLeft, Control::EffectsRight)),
            ("EUPHORIA", JACKS[place(Control::Euphoria)]),
            ("REWIND", JACKS[place(Control::Rewind)]),
        ] {
            look::letters(c, &mut cx.fonts, name, vec2(x, NAME), 30.0, Align::Center, look::PAPER);
        }
        self.draw_fader(c);
        self.draw_knob(c);
        self.draw_record(c);
        for (who, control) in Control::ALL.into_iter().enumerate() {
            let (at, lit) = (vec2(JACKS[who], ART), self.cables[who].lit);
            let near = if self.focused(who) { Ease::OutBack.at(self.since / 0.18) } else { 0.0 };
            c.scope(|c| {
                c.scale_at(at, 1.0 + 0.08 * near, 1.0 + 0.08 * near);
                match control {
                    Control::Green | Control::Red | Control::Blue => self.tile(c, at, color(control), lit),
                    Control::Euphoria => self.star(c, at, lit, cx.clock),
                    Control::Rewind | Control::Pause => {
                        let at = at + vec2(0.0, 5.0 * lit);
                        c.circle(at + vec2(0.0, 6.0 - 5.0 * lit), 45.0, look::INK);
                        c.circle(at, 43.0, look::INK);
                        c.circle(at, 37.0, look::CREAM);
                        c.circle(at, 30.0, rgb(0x2b2631).mix(color(control), 0.75 * lit));
                        let ink = look::CREAM.mix(look::INK, lit);
                        if control == Control::Pause {
                            for x in [-8.0, 8.0] {
                                c.rect(Rect::centered(at + vec2(x, 0.0), 9.0, 28.0), 2.0, ink);
                            }
                        } else {
                            for x in [-10.0, 8.0] {
                                triangle(c, at + vec2(x, 0.0), TAU / 2.0, vec2(18.0, 26.0), ink);
                            }
                        }
                    }
                    _ => {}
                }
            });
            if self.cables[who].shown > 0.02 {
                c.scope(|c| {
                    c.fade(self.cables[who].shown);
                    self.draw_tag(cx, c, who);
                });
            }
        }
    }

    /// The name of the key that a control is on.
    fn draw_tag(&self, cx: &mut Cx, c: &mut Canvas, who: usize) {
        let asked = self.ask.is_some_and(|a| a.who == who);
        let key = cx.settings.input.code(Control::ALL[who]).map(code::name).unwrap_or_default();
        let key = if asked { "?".into() } else { key };
        // Three of them are close together.
        let tight = section(who) == 1 && self.cables[place(Control::FaderMiddle)].used;
        let room = if tight { 64.0 } else { 84.0 };
        let (key, size) = theme::shrink(&mut cx.fonts, Face::Bold, &key, 25.0, 15.0, room);
        let w = (cx.fonts.width(Face::Bold, &key, size) + 18.0).max(38.0);
        let r = Rect::centered(vec2(JACKS[who], TAG), w, 34.0);
        c.rect(r.shift(0.0, 5.0).grow(3.0), 8.0, look::INK);
        let color = color(Control::ALL[who]);
        let paper = if asked { look::ACID } else { rgb(0x17131b).mix(color, self.cables[who].lit) };
        c.rect(r, 6.0, Paint::from(paper).stroke(2.5, color));
        let ink = if asked { look::INK } else { look::CREAM.mix(on(color), self.cables[who].lit) };
        c.text(&mut cx.fonts, Face::Bold, &key, vec2(JACKS[who], TAG + size * 0.36), size, Align::Center, ink);
    }

    /// A button like those on the platter.
    fn tile(&self, c: &mut Canvas, at: Vec2, color: Color, lit: f32) {
        if lit > 0.0 {
            c.light(at, 120.0, color.fade(0.8 * lit));
        }
        let r = Rect::centered(at + vec2(0.0, 5.0 * lit), 78.0, 92.0);
        c.rect(r.grow(6.0).shift(0.0, 7.0 - 5.0 * lit), 22.0, look::INK);
        c.rect(r.grow(5.0), 20.0, look::INK);
        c.rect(r, 16.0, look::CREAM);
        c.rect(r.grow(-6.0), 11.0, look::INK);
        let top = color.mix(Color::WHITE, 0.35 * lit);
        c.rect(r.grow(-9.0), 9.0, Paint::vertical(top.mix(Color::WHITE, 0.12), top.scale(0.86)));
        c.rect(Rect::new(r.x + 18.0, r.y + 16.0, r.w - 36.0, 7.0), 3.5, Color::WHITE.fade(0.75));
    }

    fn star(&self, c: &mut Canvas, at: Vec2, lit: f32, clock: f32) {
        let blue = color(Control::Euphoria);
        if lit > 0.0 {
            c.light(at, 220.0, blue.fade(lit));
        }
        let at = at + vec2(0.0, 5.0 * lit);
        c.circle(at + vec2(0.0, 7.0 - 5.0 * lit), 58.0, look::INK);
        c.circle(at, 56.0, look::INK);
        c.circle(at, 50.0, look::CREAM);
        c.circle(at, 42.0, look::INK);
        c.circle(at, 39.0, Paint::vertical(blue.mix(Color::WHITE, 0.15 + 0.4 * lit), blue.scale(0.8)));
        let since = self.cables[place(Control::Euphoria)].since;
        c.scope(|c| {
            c.rotate_at(at, 0.10 * (clock * 1.3).sin() + TAU * Ease::OutCubic.at(since / 0.9));
            c.star(at, 27.0 + 8.0 * lit, Color::WHITE);
        });
    }

    fn draw_fader(&self, c: &mut Canvas) {
        let sides = [Control::FaderLeft, Control::FaderRight].map(place);
        let (left, right) = (JACKS[sides[0]], JACKS[sides[1]]);
        for (who, x) in [(sides[0], left), (sides[1], right)] {
            let lit = self.cables[who].lit.max(if self.focused(who) { 0.35 } else { 0.0 });
            let angle = if who == sides[0] { TAU / 2.0 } else { 0.0 };
            triangle(c, vec2(x, ART - 70.0), angle, vec2(22.0, 28.0), TRIM.fade(0.6).mix(look::ACID, lit));
        }
        let middle = &self.cables[place(Control::FaderMiddle)];
        if middle.shown > 0.02 {
            let lit = middle.lit.max(if self.focused(place(Control::FaderMiddle)) { 0.35 } else { 0.0 });
            let paint = TRIM.fade(0.6).mix(look::ACID, lit).fade(middle.shown);
            triangle(c, vec2((left + right) / 2.0, ART - 70.0), -UP, vec2(22.0, 28.0), paint);
        }
        for i in 0..5 {
            let x = left + (right - left) * i as f32 / 4.0;
            c.rect(Rect::centered(vec2(x, ART + 48.0), 4.0, 14.0), 0.0, TRIM.fade(0.6));
        }
        let track = Rect::new(left - 12.0, ART - 10.0, right - left + 24.0, 20.0);
        c.rect(track.grow(4.0), 14.0, look::INK);
        // The side that is open.
        let x = (left + right) / 2.0 + self.fader.value * (right - left) / 2.0;
        let middle = (left + right) / 2.0;
        c.rect(Rect::new(middle.min(x), ART - 4.0, (x - middle).abs(), 8.0), 0.0, look::ACID);
        let knob = Rect::centered(vec2(x, ART), 46.0, 78.0);
        c.rect(knob.grow(6.0).shift(0.0, 6.0), 14.0, look::INK);
        c.rect(knob.grow(5.0), 13.0, look::INK);
        c.rect(knob, 9.0, Paint::horizontal(rgb(0xf23a2a), rgb(0xb01a14)));
        c.rect(Rect::centered(knob.center(), 6.0, 60.0), 2.0, look::CREAM);
    }

    fn draw_knob(&self, c: &mut Canvas) {
        let at = vec2(between(Control::EffectsLeft, Control::EffectsRight), ART);
        let orange = color(Control::EffectsLeft);
        let v = self.knob.value.clamp(-1.0, 1.0) * 0.36;
        c.arc(at, 70.0, 15.0, -0.375, 0.75, look::INK);
        c.arc(at, 67.0, 9.0, -0.365, 0.73, rgb(0x2b2631));
        if v.abs() > 0.004 {
            c.arc(at, 67.0, 9.0, v.min(0.0), v.abs(), Paint::from(orange).glow(14.0, orange.fade(0.5)));
        }
        c.circle(at + vec2(0.0, 6.0), 49.0, look::INK);
        c.circle(at, 48.0, look::INK);
        c.circle(at, 41.0, Paint::vertical(rgb(0x8a8494), rgb(0x57515f)));
        c.circle(at, 30.0, rgb(0x6d6777));
        c.scope(|c| {
            c.rotate_at(at, v * TAU);
            c.rect(Rect::new(at.x - 4.5, at.y - 38.0, 9.0, 28.0), 3.0, look::ACID);
        });
    }

    fn draw_record(&self, c: &mut Canvas) {
        let (at, r) = RECORD;
        c.circle(at + vec2(0.0, 7.0), r + 24.0, look::INK);
        c.circle(at, r + 22.0, look::INK);
        c.circle(at, r + 15.0, Paint::vertical(rgb(0xa49dae), rgb(0x7d7688)));
        const DOTS: usize = 36;
        let push = ((self.speed - 1.0).abs() / 3.0).min(1.0);
        for i in 0..DOTS {
            let place = i as f32 / DOTS as f32;
            // Two lights run around with the record and leave a trail.
            let behind = ((self.angle / TAU - place) * self.speed.signum() * 2.0).rem_euclid(1.0);
            let lit = (-3.5 * behind).exp() * (0.35 + 0.65 * push);
            let to = Vec2::from_angle(place * TAU + UP) * (r + 8.5);
            let paint = rgb(0x3a3440).mix(look::ACID, 0.55 + 0.45 * lit);
            c.circle(at + to, 3.4 + 1.6 * lit * push, paint);
        }
        c.circle(at, r + 3.0, look::INK);
        theme::record(c, at, r, self.angle, 1.0, look::PINK);
        // How hard it is pushed, from the top to either side.
        if self.still < 0.16 {
            let sweep = (self.speed / 16.0).clamp(-0.48, 0.48);
            let paint = Paint::from(look::PINK.mix(Color::WHITE, 0.25)).glow(18.0, look::PINK.fade(0.7));
            c.arc(at, r + 1.0, 11.0, sweep.min(0.0), sweep.abs(), paint);
        }
    }

    /// How a key moves with the waves around it: how far down, and how much color it takes.
    fn swell(&self, at: Vec2, clock: f32) -> (f32, Color, f32) {
        let (mut down, mut most, mut tint) = (0.0, 0.0, Color::WHITE);
        for w in &self.waves {
            let far = (at.distance(w.at) - 780.0 * w.t) / 60.0;
            let k = (-far * far).exp() * (1.0 - w.t / 0.8) * (w.t / 0.05).min(1.0);
            down += 0.45 * k;
            if k > most {
                (most, tint) = (k, w.color);
            }
        }
        if let Some(ask) = self.ask {
            let k =
                (0.5 + 0.5 * (clock * 5.5 - at.x * 0.009 - at.y * 0.005).sin()).powi(3) * (ask.since / 0.2).min(1.0);
            down -= 0.5 * k;
            if k * 0.55 > most {
                (most, tint) = (k * 0.55, color(Control::ALL[ask.who]));
            }
        }
        (down, tint, most.min(1.0))
    }

    fn draw_keys(&self, cx: &mut Cx, c: &mut Canvas, layer: Layer) {
        if layer == Layer::Free {
            case(c, Rect::new(board::PLACE.x, board::PLACE.y, board::SIZE.x, board::SIZE.y).grow(17.0), 22.0, 16.0);
        }
        let config = &cx.settings.input;
        let pointed = (self.ask.is_some() || cx.desk.still < 3.0).then(|| self.key_at(self.pointer)).flatten();
        for &(code, r) in &self.keys {
            let control = config.control(code);
            let who = Control::ALL.iter().position(|c| Some(*c) == control);
            // Its cable is somewhere else for now.
            let who = who.filter(|&i| matches!(self.cables[i].plug, Plug::In));
            let clear = who.map_or(0.0, |i| self.cables[i].clear);
            let own = match who {
                None => Layer::Free,
                Some(_) if clear > 0.02 => Layer::Clear,
                Some(_) => Layer::Faint,
            };
            if own != layer {
                continue;
            }
            let (swell, tint, k) = self.swell(r.center(), cx.clock);
            let down = (self.depth[code as usize].value + swell).clamp(-0.8, 1.2);
            let lit = self.depth[code as usize].value.clamp(0.0, 1.0);
            let plain = if r.w > board::UNIT { rgb(0x37303f) } else { rgb(0x2b2531) };
            let face = match who {
                Some(i) => plain.mix(color(Control::ALL[i]), 0.35 + 0.65 * clear).mix(Color::WHITE, 0.45 * lit),
                None => plain.mix(tint, 0.65 * k).mix(look::PAPER, 0.5 * lit),
            };
            let all = r.grow(-2.5);
            c.rect(all, 11.0, look::INK);
            let side = Rect::new(all.x + 2.5, all.y + 6.0 + 8.0 * down, all.w - 5.0, all.h - 8.5 - 8.0 * down);
            c.rect(side, 9.0, face.scale(0.42));
            let top = Rect::new(all.x + 5.0, all.y + 2.5 + 8.0 * down, all.w - 10.0, all.h - 14.0);
            let shine = if pointed == Some(code) { 0.9 } else { 0.22 };
            c.rect(
                top,
                8.0,
                Paint::vertical(face.mix(Color::WHITE, 0.10), face.scale(0.90)).stroke(2.0, Color::WHITE.fade(shine)),
            );
            let ink = if who.is_some() { on(face) } else { look::PAPER.fade(0.62).mix(Color::WHITE, k.max(lit)) };
            let arrow = match code {
                0x25 => Some(TAU / 2.0),
                0x26 => Some(UP),
                0x27 => Some(0.0),
                0x28 => Some(-UP),
                _ => None,
            };
            if let Some(angle) = arrow {
                triangle(c, vec2(top.x + 17.0, top.bottom() - 17.0), angle, vec2(14.0, 18.0), ink);
            } else if !matches!(code, 0 | 0x20) {
                let name = code::name(code);
                let size = if name.chars().count() == 1 { 25.0 } else { 17.0 };
                let (name, size) = theme::shrink(&mut cx.fonts, Face::Bold, &name, size, 11.0, top.w - 14.0);
                let at = vec2(top.x + 8.0, top.bottom() - 9.0);
                c.text(&mut cx.fonts, Face::Bold, &name, at, size, Align::Left, ink);
            }
        }
    }

    fn draw_pad(&self, cx: &mut Cx, c: &mut Canvas) {
        let pad = PAD;
        c.rect(pad.shift(10.0, 18.0), 16.0, Paint::from(rgba(0, 0.6)).soft(24.0));
        c.rect(pad.grow(6.0).shift(0.0, 4.0), 22.0, look::INK);
        c.rect(pad, 16.0, Paint::vertical(rgb(0x2a2430), rgb(0x17131b)));
        c.rect(pad.grow(-7.0), 10.0, Paint::none().stroke(2.5, look::PINK.fade(0.8)));
        // Arrows run in the direction that is forward.
        c.scope(|c| {
            c.clip(pad.grow(-12.0));
            c.rotate_at(pad.center(), self.forward.value);
            let push = if self.still < 0.16 { (self.raw as f32 / 8.0).clamp(-1.0, 1.0) } else { 0.0 };
            for i in 0..7 {
                let k = (i as f32 / 7.0 + self.angle / TAU / 7.0).fract();
                let at = pad.center() + vec2(0.0, 190.0 - 380.0 * k);
                let paint = look::PINK.fade((0.30 + 0.6 * push.abs()) * (k * (1.0 - k) * 4.0));
                for side in [-1.0, 1.0] {
                    c.line(at, at + vec2(34.0 * side, 26.0), 11.0, paint);
                }
            }
        });
        let at = PAD.center() + self.mouse;
        let config = &cx.settings.input;
        let paint = |code: u8| {
            let lit = self.depth[code as usize].value.clamp(0.0, 1.0);
            let own = Control::ALL.iter().position(|c| config.control(code) == Some(*c));
            let own = own.filter(|&i| matches!(self.cables[i].plug, Plug::In));
            own.map_or(rgb(0xe9e1d4), |i| color(Control::ALL[i])).mix(look::ACID, 0.7 * lit)
        };
        let (w, h) = (MOUSE.x, MOUSE.y);
        let body = Rect::centered(at, w, h);
        c.rect(body.shift(10.0, 18.0), 52.0, Paint::from(rgba(0, 0.7)).soft(20.0));
        for code in [code::SIDE_FORWARD, code::SIDE_BACK] {
            if let Some(r) = Self::part(code) {
                let r = r.shift(at.x, at.y);
                c.rect(r.grow(4.0), 9.0, look::INK);
                c.rect(r, 6.0, paint(code));
            }
        }
        c.rect(body.grow(6.0).shift(0.0, 5.0), 58.0, look::INK);
        c.rect(body, 52.0, Paint::vertical(rgb(0xe9e1d4), rgb(0xb9afa6)));
        for (code, radii) in [(code::LEFT_BUTTON, [50.0, 4.0, 4.0, 4.0]), (code::RIGHT_BUTTON, [4.0, 50.0, 4.0, 4.0])] {
            let down = 3.0 * self.depth[code as usize].value;
            let half = Rect::new(if code == code::LEFT_BUTTON { body.x } else { at.x }, body.y, w / 2.0, 80.0);
            c.shape(ShapeKind::Corners, half, 0.0, radii, look::INK);
            let top = Rect::new(half.x + 2.0, half.y + 2.0 + down, half.w - 4.0, half.h - 7.0);
            c.shape(ShapeKind::Corners, top, 0.0, radii.map(|r: f32| (r - 2.0).max(2.0)), paint(code));
        }
        let wheel = Rect::new(at.x - 11.0, body.y + 14.0, 22.0, 54.0);
        c.rect(wheel.grow(5.0), 16.0, look::INK);
        let part = |i: usize| [code::WHEEL_UP, code::MIDDLE_BUTTON, code::WHEEL_DOWN][i];
        for i in 0..3 {
            let r = Rect::new(wheel.x + 2.0, wheel.y + 1.0 + 18.0 * i as f32, wheel.w - 4.0, 15.0);
            let lit = paint(part(i));
            c.rect(r, 4.0, if lit == paint(0) { rgb(0x8a8494) } else { lit });
        }
        c.star(at + vec2(0.0, 42.0), 22.0, Paint::from(look::PINK).stroke(3.0, look::INK));
    }

    fn draw_choices(&self, cx: &mut Cx, c: &mut Canvas) {
        c.rect(CHOICES.shift(12.0, 20.0), 14.0, Paint::from(rgba(0, 0.6)).soft(26.0));
        c.rect(CHOICES.grow(6.0).shift(0.0, 4.0), 18.0, look::INK);
        c.rect(CHOICES, 12.0, Paint::vertical(rgb(0x2a2430), rgb(0x17131b)));
        for (i, choice) in Choice::ALL.into_iter().enumerate() {
            let input = &cx.settings.input;
            let (name, value) = match choice {
                Choice::Speed => ("Mouse speed", format!("{:.2}x", input.mouse.sensitivity)),
                Choice::Forward => ("Forward", {
                    let (up, right) = (input.mouse.forward.up(), input.mouse.forward.right());
                    format!("{} / {}", if up { "Up" } else { "Down" }, if right { "Right" } else { "Left" })
                }),
                Choice::Fader => ("Crossfade", input.fader_keys.name().into()),
                Choice::Reset => ("Reset", String::new()),
            };
            let r = Self::row(i);
            let near = self.ask.is_none() && self.focus == Focus::Choice(i);
            if near {
                look::mark(c, Rect::new(r.x + 14.0, r.y + 5.0, r.w - 34.0, r.h - 10.0), i as f32, self.since);
            }
            let ink = if near { Color::WHITE } else { rgb(0xb4aeb0) };
            let base = r.center().y + 10.0;
            theme::label(c, &mut cx.fonts, name, vec2(r.x + 20.0, base), 26.0, Align::Left, ink);
            let right = r.right() - 36.0;
            theme::label(c, &mut cx.fonts, &value, vec2(right, base), 26.0, Align::Right, ink);
            if near && !value.is_empty() {
                let left = right - cx.fonts.width(Face::Bold, &value, 26.0);
                triangle(c, vec2(left - 17.0, base - 9.0), TAU / 2.0, vec2(14.0, 20.0), Color::WHITE);
                triangle(c, vec2(right + 17.0, base - 9.0), 0.0, vec2(14.0, 20.0), Color::WHITE);
            }
        }
    }

    /// Either those that stand out, or the others and what is below all of them.
    fn draw_cables(&self, cx: &mut Cx, c: &mut Canvas, clear: bool) {
        let (mut order, chosen) = self.order();
        order.retain(|&i| (self.cables[i].clear > 0.02) == clear);
        if clear {
            for i in order {
                self.draw_cable(c, i, &self.cables[i].rope.curve(), Some(i) == chosen);
            }
            return;
        }
        let curves: Vec<_> = self.cables.iter().map(|cable| cable.rope.curve()).collect();
        let cord = self.cord.curve();
        let all = |curve: &rope::Curve| (0.0, curve.length());
        for (curve, k) in curves.iter().zip(self.cables.iter().map(|c| c.clear * c.shown)).chain([(&cord, 1.0)]) {
            if k > 0.02 {
                curve.draw(c, all(curve), 8.0, vec2(7.0, 14.0), Paint::from(rgba(0, 0.40 * k)).soft(8.0));
            }
        }
        let jack = |c: &mut Canvas, at: Vec2, r: f32, color: Color| {
            c.circle(at, r + 5.0, look::INK);
            c.circle(at, r, rgb(0xa49dae));
            c.circle(at, r - 4.0, color.scale(0.75));
        };
        let at = vec2(RECORD.0.x, JACK + self.away().0);
        jack(c, at, 15.0, look::PINK);
        cord.draw(c, all(&cord), 18.0, Vec2::ZERO, look::INK);
        cord.draw(c, all(&cord), 10.0, Vec2::ZERO, look::PINK);
        cord.draw(c, all(&cord), 2.5, vec2(-1.5, -1.5), Color::WHITE.fade(0.45));
        if self.still < 0.3 {
            // It carries what the hand does up to the record.
            let far = cord.length() * (1.0 - (cx.clock * 2.6).fract());
            let k = (self.raw as f32 / 5.0).abs().min(1.0);
            let light = Paint::from(Color::WHITE.fade(0.9 * k)).soft(3.0).glow(9.0, look::PINK.fade(k));
            cord.draw(c, (far - 60.0, far), 7.0, Vec2::ZERO, light);
        }
        for i in 0..COUNT {
            if self.cables[i].shown > 0.02 {
                c.scope(|c| {
                    c.fade(self.cables[i].shown);
                    jack(c, self.jack(i), 12.0, color(Control::ALL[i]));
                });
            }
        }
        for i in order {
            self.draw_cable(c, i, &curves[i], false);
        }
    }

    fn draw_cable(&self, c: &mut Canvas, who: usize, curve: &rope::Curve, near: bool) {
        let (cable, color) = (&self.cables[who], color(Control::ALL[who]));
        if !cable.used {
            return;
        }
        let all = (0.0, curve.length());
        if near {
            curve.draw(c, all, 11.0 + 5.0 * cable.clear, Vec2::ZERO, Color::WHITE);
        }
        let k = cable.clear;
        curve.draw(c, all, 7.0 + 4.0 * k, Vec2::ZERO, look::INK.fade(0.25 + 0.75 * k));
        curve.draw(c, all, 4.0 + 2.5 * k, Vec2::ZERO, color.mix(Color::WHITE, 0.35 * cable.lit).fade(0.22 + 0.78 * k));
        if k > 0.02 {
            curve.draw(c, all, 2.0, vec2(-1.2, -1.2), Color::WHITE.fade(0.45 * k));
        }
        // From the key up to the control.
        if cable.since < 0.24 {
            let far = curve.length() * (1.0 - cable.since / 0.20);
            let light = Paint::from(Color::WHITE).soft(3.0).glow(14.0, color);
            curve.draw(c, (far - 40.0, far + 40.0), 9.0, Vec2::ZERO, light);
        }
    }

    /// The cables from the lowest to the highest, and the chosen one, which is on top.
    fn order(&self) -> (Vec<usize>, Option<usize>) {
        let chosen = (0..COUNT).find(|&i| self.focused(i));
        ((0..COUNT).filter(|&i| Some(i) != chosen).chain(chosen).collect(), chosen)
    }

    fn draw_plugs(&self, c: &mut Canvas) {
        let (order, chosen) = self.order();
        for i in order.into_iter().filter(|&i| self.cables[i].used) {
            let color = rgb(0x37303f).mix(color(Control::ALL[i]), 0.35 + 0.65 * self.cables[i].clear);
            self.draw_plug(c, &self.cables[i], color, Some(i) == chosen);
        }
    }

    fn draw_plug(&self, c: &mut Canvas, cable: &Cable, color: Color, near: bool) {
        let end = cable.rope.end();
        let to = match cable.plug {
            Plug::Loose => cable.rope.heading(),
            _ => Vec2::Y,
        };
        let tip = end + to * GRIP;
        if matches!(cable.plug, Plug::In) {
            c.ellipse(tip, 12.0, 8.0, look::INK);
        } else {
            c.line(end + to * 24.0, tip + to * 14.0, 13.0, look::INK);
            c.line(end + to * 24.0, tip + to * 12.0, 6.0, rgb(0xd9d2c8));
        }
        let (a, b) = (end - to * 2.0, end + to * 24.0);
        if near {
            c.line(a, b, 25.0, Color::WHITE);
        }
        c.line(a, b, 20.0, look::INK);
        c.line(a, b, 13.0, color.scale(0.9));
        c.line(a + vec2(-3.0, 1.0), b + vec2(-3.0, -2.0), 3.0, Color::WHITE.fade(0.6));
        c.line(end + to * 8.0 - to.perp() * 5.0, end + to * 8.0 + to.perp() * 5.0, 3.0, look::INK.fade(0.5));
    }
}
