//! Help panel with preset arrangements and basic instructions.

use crate::app::Cx;
use crate::look;
use crate::screens::editor::Editor;
use crate::widgets::{Look, button, card, paragraph};
use djc_core::Difficulty;
use djc_edit::Sheet;
use djc_edit::mix::Start;
use djc_ui::{Canvas, Rect};

impl Editor {
    pub(super) fn guide_open(&self) -> bool {
        self.mix.guide && self.doc.project().mix.is_some()
    }

    /// Smaller for one song, which has no presets.
    fn guide_at(&self) -> Rect {
        let h = if self.doc.project().sources.len() > 1 { 378.0 } else { 252.0 };
        Rect::new(1010.0, 1070.0 - h, 880.0, h)
    }

    pub(super) fn draw_guide(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if !self.guide_open() {
            return;
        }
        let r = self.guide_at();
        card(c, cx, r, 20.0, "Start your mix", look::CREAM);
        let x = r.x + 20.0;
        let sing = self.doc.project().has_stems();
        let two = self.doc.project().sources.len() > 1;
        if two {
            let starts = [
                ("SWAP EVERY 8 BARS", Start::Swap { bars: 8 }, true),
                ("SWAP EVERY 4 BARS", Start::Swap { bars: 4 }, true),
                ("A, THEN B", Start::OneAfterTheOther { blend: 8 }, true),
                ("A SINGS OVER B", Start::Sing { song: 0 }, sing),
                ("B SINGS OVER A", Start::Sing { song: 1 }, sing),
                ("BOTH, ALL THE TIME", Start::Together, true),
            ];
            let w = (r.w - 40.0 - 16.0) / 3.0;
            for (i, (name, start, usable)) in starts.into_iter().enumerate() {
                let b = Rect::new(x + (i % 3) as f32 * (w + 8.0), r.y + 74.0 + (i / 3) as f32 * 52.0, w, 44.0);
                let look = if !usable {
                    Look::Off
                } else if i == 0 {
                    Look::Main
                } else {
                    Look::Plain
                };
                if button(c, cx, ("start", i), b, name, look) {
                    self.begin_with(start);
                }
                if !usable {
                    self.mix.tip(
                        cx,
                        b,
                        "Needs the stems of both songs, which are being separated or can be asked for above",
                    );
                }
            }
        }
        let tips = [
            "Crossfader: click its A, BOTH or B strip to choose who is heard from there on.",
            "Clips: drag to move, drag the ends to trim and the round handles to fade. SLICE cuts.",
            "Tracks: M mutes, S plays only that one. G, R and B say which button it belongs to.",
            "START and END above the tracks: drag them to choose which part the game plays.",
            "SPACE plays. SAVE puts the mix into the game, as soon as Compose has notes.",
        ];
        let mut y = r.bottom() - 166.0;
        for t in tips {
            c.circle(djc_ui::vec2(x + 5.0, y - 6.0), 3.5, look::PINK);
            y = paragraph(c, cx, x + 18.0, y, r.w - 60.0, 19.0, look::DUST, t) + 8.0;
        }
        if button(
            c,
            cx,
            "guide close",
            Rect::new(r.right() - 130.0, r.bottom() - 58.0, 110.0, 42.0),
            "CLOSE",
            Look::Plain,
        ) {
            self.mix.guide = false;
        }
    }

    fn begin_with(&mut self, start: Start) {
        self.doc.edit("Start the mix", |p| {
            // Crossfades are stored per difficulty, so at least one is needed.
            if p.charts.is_empty() {
                p.charts.insert(Difficulty::Expert, Sheet { level: 5, chart: Default::default() });
            }
            p.start_with(start);
        });
        self.mix.selection.clear();
        self.mix.automatic = false;
        // Close it to show the result.
        self.mix.guide = false;
    }

    /// The guide is drawn over the rows.
    pub(super) fn over_guide(&self, cx: &Cx) -> bool {
        self.guide_open() && self.guide_at().contains(cx.desk.pointer)
    }
}
