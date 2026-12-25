//! Mouse editing of the rows.

use super::clips::{TITLE, between, covers};
use super::fader::{handle_at, lane, position_at};
use super::{FADER, FLOOR, Knob, Place, Tool, View};
use crate::app::Cx;
use crate::look;
use crate::screens::editor::Editor;
use djc_core::{FaderChange, FaderPos, Tick};
use djc_edit::mix::{Clip, Edge, Mix, Point, fader_at, move_fader, paint_fader, remove_fader, set_fader};
use djc_ui::{Canvas, Cursor, Id, MouseButton, Paint, Rect, Vec2, rgb, rgba, vec2};

/// Current drag. Changes are always made to `before`, so errors do not add up.
pub enum Drag {
    Move {
        before: Mix,
        from: f64,
        row: usize,
        clicked: u32,
        moved: bool,
    },
    Edge {
        before: Mix,
        id: u32,
        hold: Hold,
    },
    Select {
        from: (f64, f32),
        also: Vec<u32>,
    },
    Paint {
        before: Vec<FaderChange>,
        from: Tick,
        pos: FaderPos,
    },
    Handle {
        before: Vec<FaderChange>,
        handle: usize,
    },
    Point {
        row: u32,
        knob: Knob,
        before: Vec<Point>,
        /// `before` without the point being dragged.
        others: Vec<Point>,
    },
}

/// Part of a clip under the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Trim(Edge),
    Fade(Edge),
    Loop,
    Body,
}

/// Width of the trim zone at each end.
const GRIP: f32 = 9.0;

impl Hold {
    /// `r` is the clip on screen.
    fn at(clip: &Clip, r: Rect, p: Vec2, view: &View) -> Self {
        // Leave most of a short clip for moving.
        let grip = GRIP.min(r.w * 0.25);
        let title = p.y < r.y + TITLE;
        if r.w > 40.0 {
            let fades = [(Edge::Start, clip.at + clip.fade_in), (Edge::End, clip.end() - clip.fade_out)];
            for (edge, at) in fades {
                if knob_place(edge, view.x(at as f64), r).distance(p) < 9.0 {
                    return Hold::Fade(edge);
                }
            }
        }
        if p.x > r.right() - grip * 1.6 && title {
            Hold::Loop
        } else if p.x < r.x + grip {
            Hold::Trim(Edge::Start)
        } else if p.x > r.right() - grip {
            Hold::Trim(Edge::End)
        } else {
            Hold::Body
        }
    }
    fn tip(self) -> &'static str {
        match self {
            Hold::Trim(_) => "Drag to make the clip shorter or longer",
            Hold::Fade(Edge::Start) => "Drag right to fade in",
            Hold::Fade(Edge::End) => "Drag left to fade out",
            Hold::Loop => "Drag right to play the clip again and again",
            Hold::Body => "Drag to move. Double-click selects the whole song. Right-click deletes",
        }
    }
}

/// The fade handle: inside the clip, below its title.
fn knob_place(edge: Edge, x: f32, r: Rect) -> Vec2 {
    let inside = match edge {
        Edge::Start => x.max(r.x + 16.0),
        Edge::End => x.min(r.right() - 16.0),
    };
    vec2(inside, r.y + TITLE + 7.0)
}

fn on_screen(clip: &Clip, lane: Rect, view: &View) -> Rect {
    let (x0, x1) = (view.x(clip.at as f64), view.x(clip.end() as f64));
    Rect::new(x0, lane.y + 3.0, (x1 - x0).max(2.0), lane.h - 7.0)
}

/// Topmost clip under the mouse. Later ones are drawn on top.
fn clip_at<'a>(mix: &'a Mix, places: &[Place], view: &View, p: Vec2) -> Option<(&'a Clip, usize, Rect)> {
    let place = places.iter().find(|r| r.lane.contains(p))?;
    let clip = mix.rows[place.row].clips.iter().rev().find(|c| covers(c, view.tick(p.x)))?;
    Some((clip, place.row, on_screen(clip, place.lane, view)))
}

impl Editor {
    pub(super) fn drop_drag(&mut self) {
        match self.mix.drag.take() {
            Some(Drag::Move { before, .. } | Drag::Edge { before, .. }) => {
                self.edit_mix("Let go", Some("mix drag"), |m| *m = before)
            }
            Some(Drag::Handle { before, .. } | Drag::Paint { before, .. }) => {
                self.set_moves("Let go", Some("mix drag"), before)
            }
            Some(Drag::Point { row, knob, before, .. }) => self.edit_mix("Let go", Some("mix drag"), |m| {
                if let Some(row) = m.rows.iter_mut().find(|r| r.id == row) {
                    knob.of_mut(row).0 = before;
                }
            }),
            _ => {}
        }
        self.doc.settle();
    }

    pub(super) fn use_hands(&mut self, cx: &mut Cx, view: &View, mix: &Mix, places: &[Place], rows: Rect) {
        let area = Rect::new(view.lanes.x, view.lanes.y, view.lanes.w, FLOOR - view.lanes.y);
        let p = cx.desk.pointer;
        let t = cx.desk.touch(Id::new("playlist"), area);
        if self.mix.drag.is_some() {
            if t.held {
                self.drag_on(cx, view, mix, places);
            } else {
                self.let_go(cx, view);
            }
            return;
        }
        let in_fader = lane(view).contains(p);
        if t.started {
            self.mix.drag =
                if in_fader { Some(self.take_fader(cx, view)) } else { self.take_row(cx, view, mix, places, t.count) };
            return;
        }
        if !t.hover {
            return;
        }
        let right = cx.desk.pressed(MouseButton::Right, area);
        if in_fader {
            let mut moves = self.moves();
            let near = handle_at(&moves, view, p.x);
            if near.is_some() {
                cx.desk.cursor = Cursor::Sideways;
            }
            if right {
                // No line nearby: remove the crossfade this range starts with.
                let before = moves.iter().rposition(|f| view.x(f.tick as f64) <= p.x);
                if let Some(handle) = near.or(before) {
                    remove_fader(&mut moves, handle);
                    self.set_moves("Remove a crossfade", None, moves);
                }
            }
            return;
        }
        if let Some((knob, r, row)) =
            places.iter().find_map(|q| q.curve.filter(|c| c.1.contains(p)).map(|c| (c.0, c.1, q.row)))
        {
            if right && let Some(i) = knob.point_at(&mix.rows[row], view, r, p) {
                self.edit_mix("Remove a point", None, |m| _ = knob.of_mut(&mut m.rows[row]).0.remove(i));
            }
            return;
        }
        let Some((clip, _, r)) = clip_at(mix, places, view, p).filter(|_| rows.contains(p)) else {
            if self.mix.tool == Tool::Select && places.iter().any(|q| q.lane.contains(p)) {
                self.mix.tip(cx, area, "Drag to select clips. The wheel scrolls, Alt + wheel zooms");
            }
            return;
        };
        if right {
            let ids = if self.mix.selection.contains(&clip.id) { self.mix.selection.clone() } else { vec![clip.id] };
            self.edit_mix("Delete clips", None, |m| m.remove(&ids));
        } else if self.mix.tool == Tool::Select {
            let hold = Hold::at(clip, r, p, view);
            cx.desk.cursor = if hold == Hold::Body { Cursor::Hand } else { Cursor::Sideways };
            self.mix.tip(cx, r, hold.tip());
        }
    }

    fn take_fader(&mut self, cx: &mut Cx, view: &View) -> Drag {
        self.guard_moves();
        let before = self.moves();
        let p = cx.desk.pointer;
        match handle_at(&before, view, p.x) {
            Some(handle) => Drag::Handle { before, handle },
            None => Drag::Paint { before, from: self.snap_mix(cx, view.tick(p.x)).max(0), pos: position_at(view, p.y) },
        }
    }

    fn take_row(&mut self, cx: &mut Cx, view: &View, mix: &Mix, places: &[Place], count: u32) -> Option<Drag> {
        let p = cx.desk.pointer;
        let tick = view.tick(p.x);
        if let Some((knob, r, row)) =
            places.iter().find_map(|q| q.curve.filter(|c| c.1.contains(p)).map(|c| (c.0, c.1, q.row)))
        {
            let before = knob.of(&mix.rows[row]).0.clone();
            let mut others = before.clone();
            if let Some(i) = knob.point_at(&mix.rows[row], view, r, p) {
                others.remove(i);
            }
            let drag = Drag::Point { row: mix.rows[row].id, knob, before, others };
            self.mix.drag = Some(drag);
            self.drag_on(cx, view, mix, places);
            return self.mix.drag.take();
        }
        let found = clip_at(mix, places, view, p);
        if self.mix.tool == Tool::Slice {
            if let Some((clip, ..)) = found {
                let (id, at) = (clip.id, self.snap_mix(cx, tick));
                self.edit_mix("Cut a clip", None, |m| m.slice(&[id], at));
            }
            return None;
        }
        let several = cx.desk.mods.ctrl || cx.desk.mods.shift;
        let Some((clip, row, r)) = found else {
            let also = if several { self.mix.selection.clone() } else { vec![] };
            return Some(Drag::Select { from: (tick, p.y + self.mix.top), also });
        };
        let picked = &mut self.mix.selection;
        if count == 2 {
            // Double click: all clips of the same song.
            let song = |c: &Clip| if let djc_edit::mix::Sound::Song(v) = c.sound { Some(v.song) } else { None };
            *picked = mix
                .clips()
                .filter(|c| c.id == clip.id || song(c).is_some() && song(c) == song(clip))
                .map(|c| c.id)
                .collect();
        } else if cx.desk.mods.ctrl {
            match picked.iter().position(|&id| id == clip.id) {
                Some(i) => _ = picked.remove(i),
                None => picked.push(clip.id),
            }
            return None;
        } else if !picked.contains(&clip.id) {
            *picked = vec![clip.id];
        }
        self.doc.project().mix.as_ref()?;
        Some(match Hold::at(clip, r, p, view) {
            Hold::Body => Drag::Move { before: mix.clone(), from: tick, row, clicked: clip.id, moved: count == 2 },
            hold => Drag::Edge { before: mix.clone(), id: clip.id, hold },
        })
    }

    fn drag_on(&mut self, cx: &mut Cx, view: &View, mix: &Mix, places: &[Place]) {
        let p = cx.desk.pointer;
        let tick = view.tick(p.x);
        // Scroll at the edges of the view.
        let push = (p.x - view.lanes.right() + 30.0).max(0.0) - (view.lanes.x + 30.0 - p.x).max(0.0);
        self.mix.left += (push.clamp(-60.0, 60.0) * 6.0 * cx.frame_time / view.zoom) as f64;
        let ids = self.mix.selection.clone();
        let Some(mut drag) = self.mix.drag.take() else { return };
        match &mut drag {
            Drag::Move { before, from, row, moved, .. } => {
                cx.desk.cursor = Cursor::Hand;
                let by = if *moved || ((tick - *from) as f32 * view.zoom).abs() > 4.0 {
                    self.snap_mix(cx, tick - *from)
                } else {
                    0
                };
                let over = places
                    .iter()
                    .find(|q| (q.lane.y..q.curve.map_or(q.lane, |c| c.1).bottom()).contains(&p.y))
                    .map_or(*row, |q| q.row);
                let rows = over as i32 - *row as i32;
                if by != 0 || rows != 0 || *moved {
                    *moved = true;
                    let mut next = before.clone();
                    next.move_clips(&ids, by, rows);
                    self.edit_mix("Move clips", Some("mix drag"), |m| *m = next);
                }
            }
            Drag::Edge { before, id, hold } => {
                cx.desk.cursor = Cursor::Sideways;
                if let Some(next) = self.pull(cx, before, *id, *hold, tick, &ids) {
                    let what = match hold {
                        Hold::Trim(_) => "Trim clips",
                        Hold::Fade(_) => "Fade clips",
                        _ => "Loop clips",
                    };
                    self.edit_mix(what, Some("mix drag"), |m| *m = next);
                }
            }
            Drag::Select { from, also } => {
                let (a, b) = (from.0.min(tick) as Tick, from.0.max(tick) as Tick);
                let (y0, y1) =
                    (from.1.min(p.y + self.mix.top) - self.mix.top, from.1.max(p.y + self.mix.top) - self.mix.top);
                let mut picked = also.clone();
                for q in places.iter().filter(|q| q.lane.y < y1 && q.lane.bottom() > y0) {
                    picked.extend(between(&mix.rows[q.row], a, b));
                }
                picked.sort();
                picked.dedup();
                self.mix.selection = picked;
            }
            Drag::Paint { before, from, pos } => {
                let to = self.snap_mix(cx, tick).max(0);
                let mut moves = before.clone();
                paint_fader(&mut moves, (*from).min(to), (*from).max(to), *pos);
                self.set_moves("Paint the crossfader", Some("mix drag"), moves);
            }
            Drag::Handle { before, handle } => {
                cx.desk.cursor = Cursor::Sideways;
                let mut moves = before.clone();
                move_fader(&mut moves, *handle, self.snap_mix(cx, tick));
                self.set_moves("Move a crossfade", Some("mix drag"), moves);
            }
            Drag::Point { row, knob, others, .. } => {
                let place = places.iter().find(|q| mix.rows[q.row].id == *row);
                if let Some((i, r)) = place.and_then(|q| Some((q.row, q.curve?.1))) {
                    let (at, value) = (self.snap_mix(cx, tick), knob.value(r, p.y));
                    let others = others.clone();
                    self.edit_mix(
                        if *knob == Knob::Volume { "Draw the volume" } else { "Draw the filter" },
                        Some("mix drag"),
                        |m| {
                            let curve = knob.of_mut(&mut m.rows[i]);
                            curve.0 = others;
                            curve.set(at, value);
                        },
                    );
                }
            }
        }
        self.mix.drag = Some(drag);
    }

    /// Applies a trim, fade or loop drag to the clip and the rest of the selection.
    fn pull(&self, cx: &Cx, before: &Mix, id: u32, hold: Hold, tick: f64, ids: &[u32]) -> Option<Mix> {
        let held = before.clip(id)?;
        let to = self.snap_mix(cx, tick);
        let mut next = before.clone();
        for &other in ids {
            let clip = before.clip(other)?;
            match hold {
                Hold::Trim(edge) => {
                    let by = to - if edge == Edge::Start { held.at } else { held.end() };
                    let within = self.doc.project().extent(clip.sound);
                    next.trim(other, edge, if edge == Edge::Start { clip.at + by } else { clip.end() + by }, within);
                }
                Hold::Loop => next.repeat_to(other, clip.end() + to - held.end()),
                Hold::Fade(Edge::Start) => {
                    next.edit_clips(&[other], |c| c.fade_in = (to - held.at).clamp(0, c.len - c.fade_out))
                }
                Hold::Fade(Edge::End) => {
                    next.edit_clips(&[other], |c| c.fade_out = (held.end() - to).clamp(0, c.len - c.fade_in))
                }
                Hold::Body => {}
            }
        }
        Some(next)
    }

    fn let_go(&mut self, cx: &mut Cx, view: &View) {
        let p = cx.desk.pointer;
        match self.mix.drag.take() {
            // A click on a clip in a selection selects only that one.
            Some(Drag::Move { clicked, moved: false, .. }) => self.mix.selection = vec![clicked],
            Some(Drag::Paint { before, from, pos }) => {
                let to = self.snap_mix(cx, view.tick(p.x)).max(0);
                if to == from {
                    // A click without a drag holds until the next move.
                    let mut moves = before;
                    if fader_at(&moves, from) != pos {
                        set_fader(&mut moves, from, pos);
                        self.set_moves("Move the crossfader", None, moves);
                    }
                }
            }
            _ => {}
        }
        self.doc.settle();
    }

    /// Preview of what a click would do.
    pub(super) fn draw_hand(&self, cx: &mut Cx, c: &mut Canvas, view: &View, mix: &Mix, places: &[Place]) {
        let p = cx.desk.pointer;
        if let Some(Drag::Select { from, .. }) = &self.mix.drag {
            let (x, y) = (view.x(from.0), from.1 - self.mix.top);
            let r = Rect::new(x.min(p.x), y.min(p.y), (p.x - x).abs(), (p.y - y).abs());
            c.rect(r, 0.0, Paint::from(look::ACID.fade(0.08)).stroke(1.5, look::ACID));
            return;
        }
        let area = Rect::new(view.lanes.x, view.lanes.y + FADER, view.lanes.w, FLOOR - view.lanes.y - FADER);
        if self.mix.drag.is_some() || !cx.desk.over(area) {
            return;
        }
        let Some((clip, _, r)) = clip_at(mix, places, view, p) else { return };
        if self.mix.tool == Tool::Slice {
            let x = view.x(self.snap_mix(cx, view.tick(p.x)) as f64);
            c.rect(Rect::new(x - 1.0, r.y - 2.0, 2.0, r.h + 4.0), 0.0, look::ACID);
            return;
        }
        if r.w > 40.0 {
            for (edge, at) in [(Edge::Start, clip.at + clip.fade_in), (Edge::End, clip.end() - clip.fade_out)] {
                c.circle(
                    knob_place(edge, view.x(at as f64), r),
                    6.0,
                    Paint::from(rgb(0xffffff)).stroke(1.5, rgba(0, 0.6)),
                );
            }
        }
        let grip = GRIP.min(r.w * 0.25);
        let hold = Hold::at(clip, r, p, view);
        let mark = |c: &mut Canvas, x: f32, on: bool| {
            c.rect(Rect::new(x, r.y + TITLE, grip, r.h - TITLE), 2.0, rgba(0xffffff, if on { 0.55 } else { 0.18 }))
        };
        mark(c, r.x, hold == Hold::Trim(Edge::Start));
        mark(c, r.right() - grip, hold == Hold::Trim(Edge::End));
        let l = Rect::new(r.right() - grip * 1.6, r.y, grip * 1.6, TITLE);
        c.rect(l, 2.0, rgba(0xffffff, if hold == Hold::Loop { 0.8 } else { 0.35 }));
        c.arc(l.center(), 4.5, 2.0, 0.1, 0.8, rgb(0x120d14));
    }
}
