//! Difficulty menu in the top bar: choose, add, set the level, delete.

use super::{Editor, TOP, Tab};
use crate::app::Cx;
use crate::widgets::{Look, Number, button, number, text};
use crate::{look, theme};
use djc_core::{Chart, Difficulty};
use djc_edit::Sheet;
use djc_ui::{Align, Canvas, Face, Key, Mods, MouseButton, Rect, ShapeKind, rgb, rgba, vec2};
use std::sync::Arc;

pub const BUTTON: Rect = Rect::new(780.0, 11.0, 250.0, 48.0);
const LIST: Rect = Rect::new(BUTTON.x, TOP + 4.0, 740.0, 4.0 * ROW + 16.0);
const ROW: f32 = 62.0;

impl Editor {
    /// Metadata applies to the whole song.
    pub(super) fn has_difficulty(&self) -> bool {
        self.tab != Tab::Metadata
    }

    pub(super) fn draw_difficulty(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let r = BUTTON;
        if button(c, cx, "difficulty", r, "", if self.picking { Look::On } else { Look::Plain }) {
            self.picking = true;
        }
        let d = self.difficulty;
        c.rect(Rect::new(r.x + 8.0, r.y + 9.0, 7.0, r.h - 18.0), 0.0, theme::difficulty(d));
        let w = theme::label(c, &mut cx.fonts, d.name(), vec2(r.x + 26.0, r.y + 33.0), 25.0, Align::Left, look::CREAM);
        if let Some(sheet) = self.doc.project().charts.get(&d) {
            // Show the note count, so an empty chart is not mistaken for lost work.
            let notes = sheet.chart.notes.len();
            text(
                c,
                cx,
                r.x + 38.0 + w,
                r.y + 32.0,
                18.0,
                look::DUST,
                &format!("{notes} {}", if notes == 1 { "note" } else { "notes" }),
            );
        }
        let arrow = vec2(r.right() - 20.0, r.center().y);
        c.scope(|c| {
            c.rotate_at(arrow, std::f32::consts::FRAC_PI_2);
            c.shape(ShapeKind::Triangle, Rect::centered(arrow, 10.0, 14.0), 0.0, [0.0; 4], look::CREAM);
        });
    }

    /// Drawn last. Everything below gets no input while it is open.
    pub(super) fn draw_difficulty_list(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if !self.picking {
            return;
        }
        c.rect(LIST, 0.0, look::sheet().stroke(1.5, rgb(0x52415b)).shadow(0.0, 8.0, 30.0, rgba(0, 0.9)));
        for (i, d) in Difficulty::ALL.into_iter().enumerate() {
            let r = Rect::new(LIST.x + 10.0, LIST.y + 10.0 + i as f32 * ROW, LIST.w - 20.0, ROW - 8.0);
            let sheet = self.doc.project().charts.get(&d).map(|s| (s.level, s.chart.notes.len()));
            c.rect(
                Rect::new(r.x, r.y, 7.0, r.h),
                0.0,
                theme::difficulty(d).scale(if sheet.is_some() { 1.0 } else { 0.4 }),
            );
            match sheet {
                Some((level, notes)) => self.draw_present(cx, c, r, d, level, notes),
                None => self.draw_missing(cx, c, r, d),
            }
        }
        // Escape or a click outside closes it.
        let outside = Rect::new(-4000.0, -4000.0, 10_000.0, 10_000.0);
        let elsewhere = !cx.desk.over(LIST) && cx.desk.pressed(MouseButton::Left, outside);
        if elsewhere || cx.desk.take(Key::Escape, Mods::NONE) {
            self.picking = false;
        }
    }

    fn draw_present(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect, d: Difficulty, level: u8, notes: usize) {
        let pick = Rect::new(r.x + 14.0, r.y, 330.0, r.h);
        if button(c, cx, ("pick", d), pick, "", if d == self.difficulty { Look::On } else { Look::Plain }) {
            self.difficulty = d;
            self.compose.selection.clear();
            self.picking = false;
        }
        theme::label(c, &mut cx.fonts, d.name(), vec2(pick.x + 16.0, r.y + 36.0), 26.0, Align::Left, look::CREAM);
        let count = format!("{notes} {}", if notes == 1 { "note" } else { "notes" });
        c.text(
            &mut cx.fonts,
            Face::Regular,
            &count,
            vec2(pick.right() - 16.0, r.y + 35.0),
            21.0,
            Align::Right,
            rgb(0xcfc4b6),
        );
        text(c, cx, pick.right() + 16.0, r.y + 35.0, 20.0, look::DUST, "Level");
        let mut value = level as f64;
        if number(
            c,
            cx,
            ("level", d),
            Rect::new(pick.right() + 72.0, r.y + 5.0, 150.0, r.h - 10.0),
            &mut value,
            &Number { range: 1.0..=10.0, step: 1.0, decimals: 0, unit: "" },
        ) {
            self.doc.edit_merged("Change level", &format!("level {d:?}"), |p| {
                if let Some(s) = p.charts.get_mut(&d) {
                    s.level = value as u8;
                }
            });
        }
        let only = self.doc.project().charts.len() < 2;
        if button(
            c,
            cx,
            ("remove", d),
            Rect::new(r.right() - 92.0, r.y + 5.0, 92.0, r.h - 10.0),
            "Delete",
            if only { Look::Off } else { Look::Plain },
        ) && !only
        {
            self.doc.edit(&format!("Delete {}", d.name()), |p| _ = p.charts.remove(&d));
            self.tell(format!("{} deleted.", d.name()), look::ACID);
        }
    }

    fn draw_missing(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect, d: Difficulty) {
        text(c, cx, r.x + 30.0, r.y + 35.0, 24.0, look::DUST, d.name());
        text(c, cx, r.x + 140.0, r.y + 35.0, 20.0, look::DUST, "Add:");
        let mut x = r.x + 190.0;
        let sources: Vec<Difficulty> = self.doc.project().charts.keys().copied().collect();
        for source in std::iter::once(None).chain(sources.into_iter().map(Some)) {
            let (name, w) = source.map_or(("empty".into(), 90.0), |s| (format!("copy {}", s.name()), 140.0));
            if button(c, cx, ("add", d, source), Rect::new(x, r.y + 7.0, w, r.h - 14.0), &name, Look::Plain) {
                let level = [2, 4, 6, 8][d as usize];
                self.doc.edit(&format!("Add {}", d.name()), |p| {
                    let chart = source
                        .and_then(|s| p.charts.get(&s))
                        .map_or_else(|| Arc::new(Chart::default()), |s| s.chart.clone());
                    p.charts.insert(d, Sheet { level, chart });
                });
                self.difficulty = d;
                self.picking = false;
            }
            x += w + 6.0;
        }
    }
}
