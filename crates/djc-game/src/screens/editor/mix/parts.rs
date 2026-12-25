//! Small widgets of the mix tab.

use crate::app::Cx;
use crate::widgets::paragraph;
use crate::{look, theme};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Paint, Rect, rgb, rgba, vec2};
use std::hash::Hash;
use std::ops::RangeInclusive;

/// Double click resets to `rest`. Returns whether the value changed.
pub fn slider(
    c: &mut Canvas,
    cx: &mut Cx,
    id: impl Hash,
    r: Rect,
    value: &mut f32,
    range: RangeInclusive<f32>,
    rest: f32,
    color: Color,
) -> bool {
    let before = *value;
    let (low, high) = (*range.start(), *range.end());
    let t = cx.desk.touch(Id::new(id), r);
    if t.hover || t.held {
        cx.desk.cursor = Cursor::Sideways;
    }
    let x_of = |v: f32| r.x + 7.0 + (r.w - 14.0) * ((v - low) / (high - low)).clamp(0.0, 1.0);
    if t.started && t.count > 1 {
        *value = rest;
    } else if t.held && t.count < 2 {
        let v = low + (high - low) * ((cx.desk.pointer.x - r.x - 7.0) / (r.w - 14.0)).clamp(0.0, 1.0);
        // Snap to the default.
        *value = if (x_of(v) - x_of(rest)).abs() < 5.0 { rest } else { (v * 100.0).round() / 100.0 };
    }
    let line = Rect::new(r.x, r.center().y - 3.0, r.w, 6.0);
    c.rect(line, 3.0, look::WELL);
    let x = x_of(*value);
    c.rect(Rect::new(line.x, line.y, x - line.x, line.h), 3.0, color.scale(0.8));
    c.rect(Rect::new(x_of(rest) - 0.75, r.y + 2.0, 1.5, r.h - 4.0), 0.0, rgba(0xffffff, 0.25));
    c.rect(
        Rect::centered(vec2(x, r.center().y), 12.0, r.h - 4.0),
        3.0,
        Paint::from(if t.hover || t.held { rgb(0xffffff) } else { rgb(0xcfc4b6) }).shadow(0.0, 1.0, 3.0, rgba(0, 0.8)),
    );
    *value != before
}

/// Small toggle with a short label. Returns whether it was clicked.
pub fn lamp(c: &mut Canvas, cx: &mut Cx, id: impl Hash, r: Rect, words: &str, on: bool, color: Color) -> bool {
    let t = cx.desk.touch(Id::new(id), r);
    if t.hover {
        cx.desk.cursor = Cursor::Hand;
    }
    let back = if on {
        color
    } else if t.hover {
        rgb(0x52415b)
    } else {
        rgb(0x34293a)
    };
    c.rect(r, 3.0, Paint::from(back).stroke(1.5, rgba(0xffffff, 0.16)));
    // Lettered like a button if it is as large as one.
    let (face, size) = if r.h > 34.0 { (Face::Poster, r.h * 0.56) } else { (Face::Bold, (r.h * 0.62).min(19.0)) };
    c.text(
        &mut cx.fonts,
        face,
        words,
        vec2(r.center().x, r.center().y + size * 0.36),
        size,
        Align::Center,
        if on { theme::INK } else { look::CREAM },
    );
    if t.clicked {
        cx.play_sfx(|s| &s.tick);
    }
    t.clicked
}

/// Tooltip below `of`, or above if there is no room.
pub fn hint(c: &mut Canvas, cx: &mut Cx, of: Rect, words: &str) {
    const SIZE: f32 = 19.0;
    const W: f32 = 360.0;
    let lines = cx.fonts.wrap(Face::Regular, words, SIZE, W);
    let w = lines.iter().map(|l| cx.fonts.width(Face::Regular, l, SIZE)).fold(0.0, f32::max) + 24.0;
    let h = lines.len() as f32 * SIZE * 1.35 + 14.0;
    let extra = ((c.bounds().w - 1920.0) / 2.0).max(0.0);
    // For large areas, next to the mouse.
    let x = if of.w > W { cx.desk.pointer.x + 16.0 } else { of.x };
    let y = if of.h > 120.0 { cx.desk.pointer.y + 26.0 } else { of.bottom() + 8.0 };
    let y = if y + h > 1080.0 { of.y.max(cx.desk.pointer.y - 40.0) - h - 8.0 } else { y };
    let r = Rect::new(x.min(1910.0 + extra - w), y, w, h);
    c.rect(r, 4.0, Paint::from(look::WELL).stroke(1.5, rgb(0x7d6c7c)).shadow(0.0, 4.0, 16.0, rgba(0, 0.8)));
    paragraph(c, cx, r.x + 12.0, r.y + 25.0, W, SIZE, look::CREAM, words);
}

pub fn progress(c: &mut Canvas, r: Rect, part: f32) {
    c.rect(r, 3.0, look::WELL);
    c.rect(Rect::new(r.x, r.y, r.w * part.clamp(0.02, 1.0), r.h), 3.0, look::PINK);
}
