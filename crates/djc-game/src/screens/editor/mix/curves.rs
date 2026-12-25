//! Automation curves for the volume and filter of a row.

use super::{Knob, View};
use crate::app::Cx;
use crate::look;
use crate::screens::editor::Editor;
use crate::widgets::text;
use djc_edit::mix::{Curve, Row};
use djc_ui::{Canvas, Color, Paint, Rect, Vec2, rgb, rgba, vec2};

impl Knob {
    pub(super) fn of(self, row: &Row) -> &Curve {
        match self {
            Knob::Volume => &row.volume,
            Knob::Filter => &row.filter,
        }
    }
    pub(super) fn of_mut(self, row: &mut Row) -> &mut Curve {
        match self {
            Knob::Volume => &mut row.volume,
            Knob::Filter => &mut row.filter,
        }
    }
    /// Minimum, default, maximum.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Knob::Volume => (0.0, 1.0, 2.0),
            Knob::Filter => (-1.0, 0.0, 1.0),
        }
    }
    pub(super) fn y(self, r: Rect, value: f32) -> f32 {
        let (low, _, high) = self.range();
        r.bottom() - 8.0 - (r.h - 16.0) * (value - low) / (high - low)
    }
    /// Snaps to the default near the middle.
    pub(super) fn value(self, r: Rect, y: f32) -> f32 {
        let (low, rest, high) = self.range();
        let v = (low + (high - low) * (r.bottom() - 8.0 - y) / (r.h - 16.0)).clamp(low, high);
        if (v - rest).abs() < 0.07 { rest } else { v }
    }
    pub(super) fn words(self, value: f32) -> String {
        match self {
            Knob::Volume => format!("{:.0} %", value * 100.0),
            Knob::Filter if value == 0.0 => "off".into(),
            Knob::Filter => {
                format!("{} {:.0} %", if value < 0.0 { "highs away" } else { "lows away" }, value.abs() * 100.0)
            }
        }
    }
    pub(super) fn point_at(self, row: &Row, view: &View, r: Rect, p: Vec2) -> Option<usize> {
        let away = |i: usize| vec2(view.x(self.of(row).0[i].at as f64), self.y(r, self.of(row).0[i].value)).distance(p);
        (0..self.of(row).0.len()).filter(|&i| away(i) < 11.0).min_by(|&a, &b| away(a).total_cmp(&away(b)))
    }
}

impl Editor {
    pub(super) fn draw_curve(&mut self, cx: &mut Cx, c: &mut Canvas, view: &View, row: &Row, knob: Knob, r: Rect) {
        c.rect(r, 0.0, rgb(0x18121b));
        let (_, rest, _) = knob.range();
        let color: Color = if knob == Knob::Volume { look::ACID } else { rgb(0xf08a18) };
        c.rect(Rect::new(r.x, knob.y(r, rest) - 0.75, r.w, 1.5), 0.0, rgba(0xffffff, 0.15));
        let curve = &knob.of(row).0;
        let place = |i: usize| vec2(view.x(curve[i].at as f64), knob.y(r, curve[i].value));
        let level = |c: &mut Canvas, a: f32, b: f32, y: f32, k: f32| {
            let (a, b) = (a.max(r.x), b.min(r.right()));
            if b > a {
                c.rect(Rect::new(a, y - 1.25, b - a, 2.5), 0.0, color.fade(k));
            }
        };
        match curve.len() {
            0 => level(c, r.x, r.right(), knob.y(r, rest), 0.4),
            n => {
                level(c, r.x, place(0).x, place(0).y, 0.8);
                level(c, place(n - 1).x, r.right(), place(n - 1).y, 0.8);
            }
        }
        for i in 1..curve.len() {
            let (a, b) = (place(i - 1), place(i));
            if b.x >= r.x && a.x <= r.right() {
                c.line(a, b, 2.5, color);
            }
        }
        let near = if cx.desk.over(r) { knob.point_at(row, view, r, cx.desk.pointer) } else { None };
        for i in 0..curve.len() {
            let p = place(i);
            if (r.x - 10.0..r.right() + 10.0).contains(&p.x) {
                c.circle(p, if near == Some(i) { 8.0 } else { 6.0 }, Paint::from(color).stroke(2.0, rgb(0xffffff)));
            }
        }
        if cx.desk.over(r) {
            let value = near.map_or_else(|| knob.value(r, cx.desk.pointer.y), |i| curve[i].value);
            text(c, cx, cx.desk.pointer.x + 14.0, r.y + 18.0, 17.0, look::CREAM, &knob.words(value));
            self.mix.tip(cx, r, "Click to add a point and drag it. Right-click a point to remove it");
        }
        c.rect(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.5), 0.0, look::LINE);
    }
}
