//! Buttons, text fields and other controls for desktop screens.
//!
//! Each call draws a control and returns what the mouse or keyboard did to it, so it belongs in
//! [`Screen::draw`](crate::app::Screen::draw). Screens store the result and act on it in the next update.

use crate::app::Cx;
use crate::{look, theme};
use djc_ui::{Align, Canvas, Clipboard, Color, Cursor, Face, Fonts, Id, Key, Mods, Paint, Rect, rgb, rgba, vec2};
use std::hash::Hash;
use std::ops::RangeInclusive;

struct System;

impl Clipboard for System {
    fn get(&mut self) -> Option<String> {
        djc_platform::clipboard_text()
    }
    fn set(&mut self, text: &str) {
        djc_platform::set_clipboard_text(text);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Plain,
    /// The suggested next action.
    Main,
    /// Selected, among several.
    On,
    /// Disabled.
    Off,
}

pub fn button(c: &mut Canvas, cx: &mut Cx, id: impl Hash, r: Rect, text: &str, look: Look) -> bool {
    let t = cx.desk.touch(Id::new(id), r);
    let usable = look != Look::Off;
    let lit = t.hover && usable;
    if lit {
        cx.desk.cursor = Cursor::Hand;
    }
    let on = matches!(look, Look::Main | Look::On);
    // Small buttons have no room for a brush stroke.
    let brush = on && r.w > 1.9 * r.h;
    let (from, to) = if lit { (rgb(0xe93bbb), rgb(0x9a1c90)) } else { (look::PINK, look::PLUM) };
    let paint = match look {
        _ if on && !brush => Paint::vertical(from, to),
        Look::Off => Paint::from(rgb(0x1a141d)),
        _ if lit && !on => Paint::vertical(rgb(0x55435e), rgb(0x3e3146)),
        _ => Paint::vertical(rgb(0x382c3e), rgb(0x281f2d)),
    };
    let drop = if t.held && usable { 2.0 } else { 0.0 };
    c.scope(|c| {
        c.translate(0.0, drop);
        c.rect(
            r,
            2.0,
            paint.stroke(1.5, rgba(0xffe8d0, if usable { 0.15 } else { 0.05 })).shadow(0.0, 3.0, 8.0, rgba(0, 0.5)),
        );
        if brush {
            let wide = Rect::new(r.x - 0.07 * r.w - 5.0, r.y - 3.0, 1.18 * r.w + 10.0, r.h + 6.0);
            look::stroke(c, wide, (r.x * 0.013 + r.y * 0.031).fract() * 40.0, 1.0, from, to);
        }
        // Names in capitals are lettered like in the menus.
        let poster = text.len() > 2 && !text.chars().any(char::is_lowercase);
        let face = if poster { Face::Poster } else { Face::Bold };
        let size = if poster { (r.h * 0.56).min(34.0) } else { (r.h * 0.5).min(27.0) };
        let text = cx.fonts.fit(face, text, size, r.w - 16.0);
        c.text(
            &mut cx.fonts,
            face,
            &text,
            vec2(r.center().x, r.center().y + size * if poster { 0.37 } else { 0.35 }),
            size,
            Align::Center,
            match look {
                Look::Off => Paint::from(rgb(0x5d505d)),
                _ if on => Paint::from(Color::WHITE).shadow(1.5, 2.0, 1.0, rgba(0, 0.7)),
                _ => Paint::from(look::CREAM),
            },
        );
    });
    let clicked = t.clicked && usable;
    if clicked {
        cx.play_sfx(|s| &s.tick);
    }
    clicked
}

/// Choices side by side. Returns the one clicked.
pub fn choice(c: &mut Canvas, cx: &mut Cx, id: &str, r: Rect, names: &[&str], chosen: Option<usize>) -> Option<usize> {
    let w = (r.w + 6.0) / names.len() as f32;
    let mut clicked = None;
    for (i, name) in names.iter().enumerate() {
        let look = if chosen == Some(i) { Look::On } else { Look::Plain };
        if button(c, cx, (id, i), Rect::new(r.x + i as f32 * w, r.y, w - 6.0, r.h), name, look) {
            clicked = Some(i);
        }
    }
    clicked
}

/// The dark box around text that can be edited.
fn well(c: &mut Canvas, r: Rect, focused: bool, hover: bool, wrong: bool) {
    let edge = match (wrong, focused, hover) {
        (true, ..) => theme::RED,
        (_, true, _) => look::ACID,
        (_, _, true) => rgb(0x8d7b8c),
        _ => look::LINE,
    };
    c.rect(r, 3.0, Paint::from(look::WELL).stroke(2.0, edge));
}

const PAD: f32 = 14.0;

/// Text with its cursor and selection, scrolled to keep the cursor in sight.
fn line(c: &mut Canvas, cx: &mut Cx, id: Id, r: Rect, value: &mut String, hint: &str, wrong: bool) -> bool {
    let size = (r.h * 0.52).min(28.0);
    let inner = Rect::new(r.x + PAD, r.y, r.w - 2.0 * PAD, r.h);
    // The scroll is derived from the cursor alone, so nothing has to be stored between frames.
    let scroll = |fonts: &mut Fonts, text: &str, cursor: usize| {
        (fonts.width(Face::Regular, &text[..cursor.min(text.len())], size) - inner.w + 4.0).max(0.0)
    };
    let shown = value.clone();
    let shift = if cx.desk.focused(id) && shown.is_char_boundary(cx.desk.selection().0.min(shown.len())) {
        scroll(&mut cx.fonts, &shown, cx.desk.selection().0)
    } else {
        0.0
    };
    let fonts = &mut cx.fonts;
    let changed = cx
        .desk
        .edit_line(id, r, value, &mut System, |x| fonts.nearest(Face::Regular, &shown, size, x - inner.x + shift));
    let focused = cx.desk.focused(id) && !cx.desk.blocked;
    let hover = cx.desk.over(r);
    well(c, r, focused, hover, wrong);
    let base = r.center().y + size * 0.35;
    if !focused {
        let (text, color) = if value.is_empty() { (hint, rgb(0x766a72)) } else { (value.as_str(), look::CREAM) };
        let text = cx.fonts.fit(Face::Regular, text, size, inner.w);
        c.text(&mut cx.fonts, Face::Regular, &text, vec2(inner.x, base), size, Align::Left, color);
        return changed;
    }
    let (cursor, selected) = cx.desk.selection();
    let cursor = cursor.min(value.len());
    let shift = scroll(&mut cx.fonts, value, cursor);
    let composing = cx.desk.composing.clone();
    c.scope(|c| {
        c.clip(r.grow(-3.0));
        c.translate(inner.x - shift, 0.0);
        let mut at = |i: usize| cx.fonts.width(Face::Regular, &value[..i.min(value.len())], size);
        let (from, to, pen) = (at(selected.start), at(selected.end), at(cursor));
        if to > from {
            c.rect(Rect::new(from, r.y + 6.0, to - from, r.h - 12.0), 2.0, rgb(0x7d0f74));
        }
        if composing.is_empty() {
            c.text(&mut cx.fonts, Face::Regular, value, vec2(0.0, base), size, Align::Left, look::CREAM);
        } else {
            // Unfinished input method text pushes the rest aside.
            c.text(&mut cx.fonts, Face::Regular, &value[..cursor], vec2(0.0, base), size, Align::Left, look::CREAM);
            let w = c.text(&mut cx.fonts, Face::Regular, &composing, vec2(pen, base), size, Align::Left, look::ACID);
            c.rect(Rect::new(pen, base + 5.0, w, 2.0), 0.0, look::ACID);
            c.text(&mut cx.fonts, Face::Regular, &value[cursor..], vec2(pen + w, base), size, Align::Left, look::CREAM);
        }
        if cx.clock.fract() < 0.55 || changed {
            c.rect(Rect::new(pen - 1.0, r.y + 8.0, 2.0, r.h - 16.0), 0.0, look::ACID);
        }
    });
    if cx.desk.take(Key::Enter, Mods::NONE) || cx.desk.take(Key::Escape, Mods::NONE) {
        cx.desk.set_focus(None);
    }
    changed
}

/// One line of text. Returns whether it changed.
pub fn field(c: &mut Canvas, cx: &mut Cx, id: impl Hash, r: Rect, value: &mut String, hint: &str) -> bool {
    line(c, cx, Id::new(id), r, value, hint, false)
}

/// How a number may change.
pub struct Number {
    pub range: RangeInclusive<f64>,
    /// One press of a button or notch of the wheel. A tenth of it with Shift.
    pub step: f64,
    pub decimals: usize,
    pub unit: &'static str,
}

/// A number to type, step with the buttons, or change with the wheel. Returns whether it changed.
pub fn number(c: &mut Canvas, cx: &mut Cx, id: impl Hash + Copy, r: Rect, value: &mut f64, rule: &Number) -> bool {
    let before = *value;
    let b = r.h;
    let steps = button(c, cx, (id, "+"), Rect::new(r.right() - b, r.y, b, r.h), "+", Look::Plain) as i32 as f64
        - button(c, cx, (id, "-"), Rect::new(r.x, r.y, b, r.h), "–", Look::Plain) as i32 as f64
        + cx.desk.wheel_over(r) as f64;
    let mid = Rect::new(r.x + b + 6.0, r.y, r.w - 2.0 * b - 12.0, r.h);
    let key = Id::new(id);
    let show = |v: f64| format!("{v:.*}", rule.decimals);
    let was = cx.desk.focused(key);
    let mut text = if was { std::mem::take(&mut cx.desk.draft) } else { show(*value) };
    let parsed = |t: &str| t.trim().replace(',', ".").parse::<f64>().ok().filter(|v| rule.range.contains(v));
    let wrong = was && parsed(&text).is_none();
    if line(c, cx, key, mid, &mut text, "", wrong)
        && let Some(v) = parsed(&text)
    {
        *value = v;
    }
    if steps != 0.0 {
        let step = rule.step * if cx.desk.mods.shift { 0.1 } else { 1.0 };
        let digits = 10f64.powi(rule.decimals as i32);
        *value = (((*value + steps * step) * digits).round() / digits).clamp(*rule.range.start(), *rule.range.end());
        text = show(*value);
    }
    if cx.desk.focused(key) {
        cx.desk.draft = text;
    }
    let size = 21.0;
    c.text(
        &mut cx.fonts,
        Face::Regular,
        rule.unit,
        vec2(mid.right() - 12.0, r.center().y + 7.0),
        size,
        Align::Right,
        look::DUST,
    );
    *value != before
}

/// A name above a control.
pub fn caption(c: &mut Canvas, cx: &mut Cx, x: f32, y: f32, text: &str) {
    c.text(&mut cx.fonts, Face::Regular, text, vec2(x, y - 9.0), 22.0, Align::Left, look::DUST);
}

pub fn text(c: &mut Canvas, cx: &mut Cx, x: f32, y: f32, size: f32, color: Color, text: &str) -> f32 {
    c.text(&mut cx.fonts, Face::Regular, text, vec2(x, y), size, Align::Left, color)
}

/// Text wrapped to `w`. Returns where the next line would go.
pub fn paragraph(c: &mut Canvas, cx: &mut Cx, x: f32, y: f32, w: f32, size: f32, color: Color, words: &str) -> f32 {
    let lines = cx.fonts.wrap(Face::Regular, words, size, w);
    for (i, l) in lines.iter().enumerate() {
        text(c, cx, x, y + i as f32 * size * 1.35, size, color, l);
    }
    y + lines.len() as f32 * size * 1.35
}

/// A dark board with its name in a strip along the top, `inset` from the left like what the board holds.
pub fn card(c: &mut Canvas, cx: &mut Cx, r: Rect, inset: f32, heading: &str, color: Color) {
    c.rect(r, 2.0, look::sheet().stroke(2.0, look::LINE).shadow(0.0, 6.0, 24.0, rgba(0, 0.7)));
    let strip = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, 53.0);
    c.rect(strip, 0.0, Paint::vertical(rgb(0x382c3e), rgb(0x2a2130)));
    c.rect(Rect::new(strip.x, strip.bottom(), strip.w, 2.0), 0.0, look::INK);
    const SIZE: f32 = 31.0;
    let text = cx.fonts.fit(Face::Poster, &heading.to_uppercase(), SIZE, r.w - 2.0 * inset);
    let paint = Paint::from(color).shadow(1.5, 2.0, 1.0, rgba(0, 0.7));
    c.text(&mut cx.fonts, Face::Poster, &text, vec2(r.x + inset, r.y + 39.0), SIZE, Align::Left, paint);
}

/// A short help text to the right of what the mouse rests on.
pub fn tooltip(c: &mut Canvas, cx: &mut Cx, beside: Rect, words: &str) {
    const SIZE: f32 = 19.0;
    let lines = cx.fonts.wrap(Face::Regular, words, SIZE, 330.0);
    let w = lines.iter().map(|l| cx.fonts.width(Face::Regular, l, SIZE)).fold(0.0, f32::max) + 24.0;
    let r = Rect::new(beside.right() + 12.0, beside.y, w, lines.len() as f32 * SIZE * 1.35 + 14.0);
    c.rect(r, 4.0, Paint::from(look::WELL).stroke(1.5, rgb(0x7d6c7c)).shadow(0.0, 4.0, 16.0, rgba(0, 0.8)));
    paragraph(c, cx, r.x + 12.0, r.y + 25.0, 330.0, SIZE, look::CREAM, words);
}

/// A question over everything, with `words` under it unless empty. Returns the answer clicked. Enter gives the first
/// and Esc the last.
pub fn dialog(c: &mut Canvas, cx: &mut Cx, title: &str, words: &str, answers: &[&str]) -> Option<usize> {
    let area = c.bounds();
    c.rect(area.shift(-area.w / 2.0, -area.h / 2.0).grow(area.w), 0.0, rgba(0, 0.72));
    let h = if words.is_empty() { 176.0 } else { 330.0 };
    let r = Rect::new(560.0, 585.0 - h / 2.0, 800.0, h);
    card(c, cx, r, 34.0, title, look::CREAM);
    paragraph(c, cx, r.x + 34.0, r.y + 112.0, r.w - 68.0, 28.0, look::CREAM, words);
    let w = (r.w - 68.0 + 14.0) / answers.len() as f32;
    let mut picked = None;
    for (i, a) in answers.iter().enumerate() {
        let look = if i == 0 { Look::Main } else { Look::Plain };
        if button(
            c,
            cx,
            ("dialog", i),
            Rect::new(r.x + 34.0 + i as f32 * w, r.bottom() - 90.0, w - 14.0, 58.0),
            a,
            look,
        ) {
            picked = Some(i);
        }
    }
    if cx.desk.take(Key::Enter, Mods::NONE) {
        picked = Some(0);
    }
    if cx.desk.take(Key::Escape, Mods::NONE) {
        picked = Some(answers.len() - 1);
    }
    picked
}
