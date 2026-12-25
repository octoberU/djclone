//! START and END flags on the ruler, for where the song begins and ends in the game.

use super::{FLOOR, RULER, View};
use crate::app::Cx;
use crate::screens::editor::Editor;
use crate::widgets::{Look, button};
use crate::{look, theme};
use djc_core::Tick;
use djc_edit::mix::{BAR, Edge, Mix};
use djc_ui::{Align, Canvas, Cursor, Face, Id, Key, Mods, MouseButton, Paint, Rect, rgb, rgba, vec2};

const EDGES: [(Edge, &str, f32); 2] = [(Edge::Start, "START", 66.0), (Edge::End, "END", 50.0)];

/// The dragged flag and its value before.
pub struct Pull {
    edge: Edge,
    before: Option<Tick>,
}

/// Flags point into the song from their line.
fn flag(view: &View, mix: &Mix, edge: Edge, w: f32) -> Rect {
    let (start, end) = mix.ends();
    let r = if edge == Edge::Start {
        Rect::new(view.x(start as f64), RULER.y, w, RULER.h)
    } else {
        Rect::new(view.x(end as f64) - w, RULER.y, w, RULER.h)
    };
    // Shorter when close together, so both can still be grabbed.
    let room = (view.x(end as f64) - view.x(start as f64)) / 2.0;
    let short = w.min(room.max(12.0));
    if edge == Edge::Start { Rect::new(r.x, r.y, short, r.h) } else { Rect::new(r.right() - short, r.y, short, r.h) }
}

impl Editor {
    /// Darkens what the game leaves out.
    pub(super) fn draw_ends(&self, cx: &mut Cx, c: &mut Canvas, view: &View, mix: &Mix) {
        if self.doc.project().mix.is_none() {
            return;
        }
        let (start, end) = mix.ends();
        let (from, to) = (view.x(start as f64), view.x(end as f64));
        c.scope(|c| {
            c.clip(Rect::new(view.lanes.x, RULER.y, view.lanes.w, FLOOR - RULER.y));
            let h = FLOOR - RULER.y;
            let dark = rgba(0x050505, 0.74);
            if mix.cut(Edge::Start) && from > view.lanes.x {
                c.rect(Rect::new(view.lanes.x, RULER.y, from - view.lanes.x, h), 0.0, dark);
            }
            if mix.cut(Edge::End) && to < view.lanes.right() {
                c.rect(Rect::new(to, RULER.y, view.lanes.right() - to, h), 0.0, dark);
            }
            for (edge, name, w) in EDGES {
                let r = flag(view, mix, edge, w);
                let cut = mix.cut(edge);
                let held = self.mix.pulling.as_ref().is_some_and(|p| p.edge == edge);
                let hover = held || self.mix.pulling.is_none() && cx.desk.over(r);
                // Dim while the ends are not moved.
                let color = if cut || hover { look::ACID } else { rgb(0x8f922e) };
                let x = if edge == Edge::Start { r.x } else { r.right() };
                c.rect(Rect::new(x - 1.0, RULER.y, 2.0, h), 0.0, color.fade(if cut || held { 0.9 } else { 0.35 }));
                c.rect(
                    r,
                    2.0,
                    Paint::from(if hover { color.mix(rgb(0xffffff), 0.35) } else { color }).shadow(
                        0.0,
                        1.0,
                        4.0,
                        rgba(0, 0.7),
                    ),
                );
                if r.w >= w {
                    c.text(
                        &mut cx.fonts,
                        Face::Bold,
                        name,
                        vec2(r.center().x, r.y + 20.0),
                        17.0,
                        Align::Center,
                        theme::INK,
                    );
                }
            }
        });
    }

    /// Returns whether a flag is hovered or dragged, so the playhead stays put.
    pub(super) fn use_ends(&mut self, cx: &mut Cx, view: &View, mix: &Mix) -> bool {
        if self.doc.project().mix.is_none() {
            return false;
        }
        let mut busy = false;
        for (edge, name, w) in EDGES {
            let r = flag(view, mix, edge, w);
            // Skip flags outside the view.
            if self.mix.pulling.is_none() && (r.right() < view.lanes.x || r.x > view.lanes.right()) {
                continue;
            }
            let t = cx.desk.touch(Id::new(("mix end", name)), r);
            if t.hover || t.held {
                cx.desk.cursor = Cursor::Sideways;
                busy = true;
            }
            let (what, key) = if edge == Edge::Start { ("begins", "I") } else { ("ends", "O") };
            self.mix.tip(cx, r, &format!("The song {what} here in the game. Drag it from bar to bar, with Ctrl by the beat snap and with Shift freely. {key} puts it at the playhead, a right-click puts it back"));
            if t.hover && cx.desk.pressed(MouseButton::Right, r) {
                self.set_end(edge, None, None);
            }
            if t.started {
                self.mix.pulling = Some(Pull { edge, before: if edge == Edge::Start { mix.start } else { mix.end } });
            } else if t.held && self.mix.pulling.as_ref().is_some_and(|p| p.edge == edge) {
                let to = self.snap_end(cx, mix, edge, view.tick(cx.desk.pointer.x));
                self.set_end(edge, to, Some("mix end"));
            }
            if !t.held && self.mix.pulling.as_ref().is_some_and(|p| p.edge == edge) {
                self.mix.pulling = None;
                self.doc.settle();
            }
        }
        busy
    }

    /// Snaps to bars, or to the end of the clips. `None` there, for the whole mix.
    fn snap_end(&self, cx: &Cx, mix: &Mix, edge: Edge, tick: f64) -> Option<Tick> {
        let at = if cx.desk.mods.shift || cx.desk.mods.ctrl {
            self.snap_mix(cx, tick)
        } else {
            let step = self.mix_step().max(BAR) as f64;
            ((tick / step).round() * step) as Tick
        };
        let (first, last) = mix.reach();
        let all = if edge == Edge::Start { first } else { last };
        let beyond = if edge == Edge::Start { tick <= all as f64 } else { tick >= all as f64 };
        (!beyond && (tick - at as f64).abs() <= (tick - all as f64).abs()).then_some(at)
    }

    fn set_end(&mut self, edge: Edge, to: Option<Tick>, key: Option<&str>) {
        self.edit_mix(if edge == Edge::Start { "Move the start" } else { "Move the end" }, key, |m| {
            m.set_end(edge, to)
        });
    }

    /// Esc: cancels the drag and restores the old value.
    pub(super) fn drop_pull(&mut self) {
        let Some(p) = self.mix.pulling.take() else { return };
        self.set_end(p.edge, p.before, Some("mix end"));
        self.doc.settle();
    }

    /// Puts the start or end at the playhead.
    pub(super) fn end_here(&mut self, cx: &Cx, edge: Edge) {
        let exact = self.tempo().ticks(self.transport.at());
        // Snap to the beat during playback.
        let at = if self.transport.playing() { self.snap_mix(cx, exact) } else { exact.round() as Tick };
        let (start, end) = self.mixture().ends();
        if edge == Edge::Start && at > end - BAR || edge == Edge::End && at < start + BAR {
            return self.tell("The song has to be a bar long at least. Move the playhead first.", look::ACID);
        }
        self.set_end(edge, Some(at), None);
    }

    pub(super) fn end_buttons(&mut self, cx: &mut Cx, c: &mut Canvas, right: f32, y: f32, h: f32) {
        let ours = self.doc.project().mix.is_some();
        let mut x = right;
        for (edge, name, w) in [(Edge::End, "END", 66.0), (Edge::Start, "START", 84.0)] {
            x -= w;
            let r = Rect::new(x, y, w, h);
            if button(c, cx, ("mix end here", name), r, name, if ours { Look::Plain } else { Look::Off }) {
                self.end_here(cx, edge);
            }
            let (what, key) = if edge == Edge::Start { ("Begin", "I") } else { ("End", "O") };
            self.mix.tip(cx, r, &format!("{what} the song at the playhead ({key}). The rest stays in the mix, but the game leaves it out. Right-click the {name} flag to undo it"));
            x -= 6.0;
        }
    }

    pub(super) fn end_keys(&mut self, cx: &mut Cx) {
        for (key, edge) in [('i', Edge::Start), ('o', Edge::End)] {
            if self.mix.pulling.is_none() && cx.desk.take(Key::Char(key), Mods::NONE) {
                if self.doc.project().mix.is_some() { self.end_here(cx, edge) } else { self.edit_mix("", None, |_| {}) }
            }
        }
    }
}
