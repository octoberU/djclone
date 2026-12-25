use super::parts::lamp;
use super::{FADER, HEADER, View};
use crate::app::Cx;
use crate::screens::editor::Editor;
use crate::screens::editor::art::fader_color;
use crate::widgets::text;
use crate::{look, theme};
use djc_core::{FaderChange, FaderPos, Tick};
use djc_ui::{Align, Canvas, Face, Paint, Rect, rgb, rgba, vec2};
use std::sync::Arc;

pub const POSITIONS: [FaderPos; 3] = [FaderPos::Left, FaderPos::Center, FaderPos::Right];
const NAMES: [&str; 3] = ["SONG A", "BOTH", "SONG B"];
/// Grab distance of a crossfade.
const NEAR: f32 = 7.0;

pub fn lane(view: &View) -> Rect {
    Rect::new(view.lanes.x, view.lanes.y, view.lanes.w, FADER)
}

pub fn position_at(view: &View, y: f32) -> FaderPos {
    POSITIONS[(((y - view.lanes.y) / (FADER / 3.0)) as usize).min(2)]
}

pub fn handle_at(fader: &[FaderChange], view: &View, x: f32) -> Option<usize> {
    let away = |f: &FaderChange| (view.x(f.tick as f64) - x).abs();
    (0..fader.len()).filter(|&i| away(&fader[i]) < NEAR).min_by(|&a, &b| away(&fader[a]).total_cmp(&away(&fader[b])))
}

impl Editor {
    /// The moves this lane edits: automatic ones or those of the charts.
    pub(super) fn moves(&self) -> Vec<FaderChange> {
        if self.mix.automatic { self.mixture().auto.clone() } else { self.chart().map_or(vec![], |c| c.fader.clone()) }
    }

    pub(super) fn set_moves(&mut self, what: &str, key: Option<&str>, moves: Vec<FaderChange>) {
        if self.mix.automatic {
            return self.edit_mix(what, key, |m| m.auto = moves);
        }
        let (only, all) = (self.difficulty, !self.mix.only_this);
        let set = |p: &mut djc_edit::Project| {
            for (_, sheet) in p.charts.iter_mut().filter(|(d, _)| all || **d == only) {
                if sheet.chart.fader != moves {
                    Arc::make_mut(&mut sheet.chart).fader = moves.clone();
                }
            }
        };
        match key {
            Some(key) => self.doc.edit_merged(what, key, set),
            None => self.doc.edit(what, set),
        };
    }

    /// Whether the difficulties have different crossfades. Editing all at once would overwrite them.
    fn differ(&self) -> bool {
        let mut charts = self.doc.project().charts.values();
        charts.next().is_some_and(|first| charts.any(|s| s.chart.fader != first.chart.fader))
    }

    pub(super) fn draw_fader_lane(&mut self, cx: &mut Cx, c: &mut Canvas, view: &View) {
        let r = lane(view);
        let third = r.h / 3.0;
        c.scope(|c| {
            c.clip(r);
            c.rect(r, 0.0, look::WELL);
            for (i, pos) in POSITIONS.into_iter().enumerate() {
                c.rect(Rect::new(r.x, r.y + i as f32 * third, r.w, third - 1.5), 0.0, fader_color(pos).scale(0.12));
            }
            let mix = self.mixture();
            let player = self.chart().map_or(vec![], |c| c.fader.clone());
            let layers = if self.mix.automatic {
                [(&player, false), (&mix.auto, true)]
            } else {
                [(&mix.auto, false), (&player, true)]
            };
            for (moves, edited) in layers {
                self.draw_moves(cx, c, view, moves, edited);
            }
        });
        c.rect(Rect::new(r.x - HEADER, r.bottom() - 1.0, r.w + HEADER, 2.0), 0.0, look::LINE);
        self.draw_fader_header(cx, c, Rect::new(r.x - HEADER, r.y, HEADER - 4.0, r.h - 2.0));
        let tip = if self.mix.automatic {
            "The song switches by itself here. Click A, BOTH or B to switch, drag to hold it for a while, drag a white line to move it, right-click to remove it"
        } else {
            "The player moves the crossfader here. Click A, BOTH or B to switch, drag to hold it for a while, drag a white line to move it, right-click to remove it"
        };
        self.mix.tip(cx, r, tip);
    }

    fn draw_moves(&self, cx: &mut Cx, c: &mut Canvas, view: &View, moves: &[FaderChange], edited: bool) {
        if !edited && moves.is_empty() {
            return;
        }
        let r = lane(view);
        let third = r.h / 3.0;
        let (from, end) = self.mix_ends();
        let first = FaderChange { tick: from as Tick, pos: FaderPos::Center };
        let ends = moves.iter().map(|f| f.tick as f64).chain([end]);
        let mut last: Option<FaderPos> = None;
        for (f, to) in std::iter::once(&first).chain(moves).zip(ends) {
            let (x0, x1) = (view.x(f.tick as f64), view.x(to).max(view.x(f.tick as f64)));
            let row = f.pos as usize;
            let (left, right) = (x0.max(r.x), x1.min(r.right()));
            let y = r.y + row as f32 * third;
            if right > left {
                if edited {
                    let bar = Rect::new(left, y + 2.0, right - left, third - 5.0);
                    c.rect(bar, 3.0, Paint::from(fader_color(f.pos).scale(0.72)));
                    if bar.w > 74.0 {
                        c.text(
                            &mut cx.fonts,
                            Face::Bold,
                            NAMES[row],
                            vec2(bar.x + 9.0, bar.y + 18.0),
                            16.0,
                            Align::Left,
                            theme::INK,
                        );
                    }
                } else {
                    c.rect(
                        Rect::new(left, y + third / 2.0 - 2.0, right - left, 3.0),
                        0.0,
                        fader_color(f.pos).fade(0.55),
                    );
                }
            }
            if edited && last.is_some() && (r.x..=r.right()).contains(&x0) {
                let hover = cx.desk.over(r) && (cx.desk.pointer.x - x0).abs() < NEAR;
                c.rect(
                    Rect::new(x0 - 1.5, r.y, 3.0, r.h),
                    0.0,
                    if hover { rgb(0xffffff) } else { rgba(0xffffff, 0.7) },
                );
                c.rect(
                    Rect::centered(vec2(x0, r.y + (row as f32 + 0.5) * third), 9.0, third - 8.0),
                    2.0,
                    Paint::from(rgb(0xffffff)).shadow(0.0, 1.0, 3.0, rgba(0, 0.8)),
                );
            }
            last = Some(f.pos);
        }
    }

    fn draw_fader_header(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect) {
        c.rect(r, 0.0, Paint::vertical(rgb(0x2b222e), rgb(0x1c151f)));
        c.rect(Rect::new(r.x, r.y, 6.0, r.h), 0.0, look::ACID);
        theme::label(c, &mut cx.fonts, "Crossfader", vec2(r.x + 18.0, r.y + 28.0), 22.0, Align::Left, look::CREAM);
        for (i, (name, automatic, tip)) in [
            ("PLAYER", false, "Moves the player makes. They show on the highway and score points"),
            ("AUTO", true, "Moves that happen by themselves, at every difficulty. The player does nothing"),
        ]
        .into_iter()
        .enumerate()
        {
            let b = Rect::new(r.x + 18.0 + i as f32 * 82.0, r.y + 48.0, 78.0, 28.0);
            if lamp(c, cx, ("fader mode", i), b, name, self.mix.automatic == automatic, look::ACID) {
                self.mix.automatic = automatic;
            }
            self.mix.tip(cx, b, tip);
        }
        if !self.mix.automatic && self.doc.project().charts.len() > 1 {
            let b = Rect::new(r.x + 186.0, r.y + 48.0, 88.0, 28.0);
            let all = !self.mix.only_this;
            if lamp(c, cx, "fader all", b, if all { "ALL" } else { self.difficulty.name() }, all, look::ACID) {
                self.mix.only_this ^= true;
            }
            let differ = if self.differ() { " They differ now, so the next change makes them the same" } else { "" };
            self.mix.tip(
                cx,
                b,
                &if all {
                    format!("Changes the crossfades of all difficulties.{differ}")
                } else {
                    format!("Changes only {}", self.difficulty.name())
                },
            );
        }
        for (i, name) in ["A", "Both", "B"].iter().enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Bold,
                name,
                vec2(r.right() - 8.0, r.y + 21.0 + i as f32 * 30.0),
                17.0,
                Align::Right,
                fader_color(POSITIONS[i]),
            );
        }
        if self.chart().is_none() && !self.mix.automatic {
            text(c, cx, r.x + 186.0, r.y + 28.0, 16.0, look::DUST, "No difficulty");
        }
    }

    /// Edits only one difficulty if their crossfades differ. Called when the tab is first used.
    pub(super) fn guard_moves(&mut self) {
        self.mix.only_this |= self.differ();
    }
}
