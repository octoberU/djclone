//! Mix tab: arranges the clips of both songs on one beat grid, with crossfades and automation.

mod cards;
mod clips;
mod curves;
mod ends;
mod fader;
mod guide;
mod hands;
mod headers;
mod parts;
mod samples;
#[cfg(test)]
mod tests;
mod timing;
mod toolbar;

use super::transport::SNAPS;
use super::{Editor, MAIN};
use crate::app::Cx;
use crate::{look, theme};
use djc_core::{PPQ, Tick};
use djc_edit::mix::{BAR, Clip, Mix, Row, Sound};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Key, Mods, Paint, Rect, rgb, rgba, vec2};
use std::borrow::Cow;
use std::collections::HashMap;

/// Width of the row headers.
const HEADER: f32 = 330.0;
const RULER: Rect = Rect::new(30.0 + HEADER, 232.0, 1530.0, 28.0);
const FADER: f32 = 90.0;
const ROW: f32 = 80.0;
const CURVE: f32 = 66.0;
/// Bottom of the rows.
const FLOOR: f32 = 1082.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Slice,
}

/// Target of an automation curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    Volume,
    Filter,
}

pub struct MixTab {
    pub tool: Tool,
    /// Tick at the left edge, and layout units per tick.
    left: f64,
    zoom: f32,
    /// Vertical scroll.
    top: f32,
    /// The view was fitted to the song once.
    fitted: bool,
    /// The playhead was in view, so keep following it.
    following: bool,
    pub selection: Vec<u32>,
    drag: Option<hands::Drag>,
    pulling: Option<ends::Pull>,
    copied: Vec<(usize, Clip)>,
    /// Row ids with an open curve.
    curves: HashMap<u32, Knob>,
    /// The crossfader lane edits the automatic moves instead of the charts.
    automatic: bool,
    /// Crossfades are edited for the current difficulty only.
    only_this: bool,
    guide: bool,
    timing: Option<timing::Panel>,
    adding: Option<samples::Adding>,
    /// Mute and solo for songs without a mix, which have no rows to store them.
    finished: [(bool, bool); 4],
    tip: Option<(Rect, String)>,
}

impl Default for MixTab {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            left: 0.0,
            zoom: 0.02,
            top: 0.0,
            fitted: false,
            following: true,
            selection: vec![],
            drag: None,
            pulling: None,
            copied: vec![],
            curves: HashMap::new(),
            automatic: false,
            only_this: false,
            guide: false,
            timing: None,
            adding: None,
            finished: [(false, false); 4],
            tip: None,
        }
    }
}

impl MixTab {
    pub fn pause(&mut self, cx: &mut Cx) {
        if let Some(p) = &mut self.timing {
            p.pause(cx);
        }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.pulling.is_some()
    }
    /// The timing window is open. It plays its own sound.
    pub fn busy(&self) -> bool {
        self.timing.is_some()
    }

    fn tip(&mut self, cx: &Cx, r: Rect, words: &str) {
        if cx.desk.over(r) && cx.desk.still > 0.35 && !self.dragging() {
            self.tip = Some((r, words.into()));
        }
    }

    /// Gain per lane for songs without a mix.
    pub fn finished_gains(&self) -> [f32; 4] {
        let solo = self.finished.iter().any(|f| f.1);
        self.finished.map(|(mute, on)| (!mute && (on || !solo)) as u8 as f32)
    }
}

/// Visible part of the time axis.
#[derive(Clone, Copy)]
struct View {
    lanes: Rect,
    left: f64,
    zoom: f32,
}

impl View {
    fn x(&self, tick: f64) -> f32 {
        // Clamped before the cast, f32 is too coarse for far away places.
        self.lanes.x + ((tick - self.left) * self.zoom as f64).clamp(-1e5, 1e5) as f32
    }
    fn tick(&self, x: f32) -> f64 {
        self.left + ((x - self.lanes.x) / self.zoom) as f64
    }
}

/// A row on screen.
struct Place {
    row: usize,
    lane: Rect,
    curve: Option<(Knob, Rect)>,
}

const LANES: [(&str, Color); 4] =
    [("Green", theme::GREEN), ("Red", theme::RED), ("Blue", theme::BLUE), ("Always heard", rgb(0xb0b0b0))];

fn color(lane: djc_edit::mix::Route) -> Color {
    LANES[lane as usize].1
}

impl Editor {
    /// The mix, or a stand-in to draw for songs without one.
    fn mixture(&self) -> Cow<'_, Mix> {
        let p = self.doc.project();
        p.mix.as_ref().map_or_else(|| Cow::Owned(Mix::finished(&p.song)), Cow::Borrowed)
    }

    fn edit_mix(&mut self, what: &str, key: Option<&str>, f: impl FnOnce(&mut Mix)) {
        if self.doc.project().mix.is_none() {
            self.tell("This song came finished, so only its crossfades can be changed here.", look::ACID);
            return;
        }
        let f = |p: &mut djc_edit::Project| {
            if let Some(m) = &mut p.mix {
                f(m);
            }
        };
        match key {
            Some(key) => self.doc.edit_merged(what, key, f),
            None => self.doc.edit(what, f),
        };
    }

    /// Nearest grid line. The grid gets coarser as the view zooms out.
    fn snap_mix(&self, cx: &Cx, tick: f64) -> Tick {
        if cx.desk.mods.shift {
            return tick.round() as Tick;
        }
        let step = self.mix_step() as f64;
        ((tick / step).round() * step) as Tick
    }
    fn mix_step(&self) -> Tick {
        let fine = PPQ / SNAPS[self.transport.snap].0;
        [fine, PPQ, BAR, 4 * BAR].into_iter().find(|&s| s as f32 * self.mix.zoom > 7.0).unwrap_or(16 * BAR)
    }

    fn view(&self, c: &Canvas) -> View {
        // Wide windows show more of the song.
        let extra = ((c.bounds().w - 1920.0) / 2.0).max(0.0);
        let x = RULER.x - extra;
        View {
            lanes: Rect::new(x, RULER.bottom(), RULER.w + 2.0 * extra, FLOOR - RULER.bottom()),
            left: self.mix.left,
            zoom: self.mix.zoom,
        }
    }

    /// Ticks from the first clip to the end of the last.
    fn mix_ends(&self) -> (f64, f64) {
        let (from, to) = self.mixture().reach();
        (from as f64, to as f64)
    }

    fn fit_view(&mut self, w: f32) {
        let (from, to) = self.mix_ends();
        self.mix.zoom = (w as f64 * 0.985 / (to - from)) as f32;
        self.mix.left = from;
    }

    fn places(&self, mix: &Mix, view: &View) -> Vec<Place> {
        let mut y = view.lanes.y + FADER - self.mix.top;
        let mut out = vec![];
        for (row, r) in mix.rows.iter().enumerate() {
            let lane = Rect::new(view.lanes.x, y, view.lanes.w, ROW);
            y += ROW;
            let curve = self.mix.curves.get(&r.id).map(|&knob| (knob, Rect::new(lane.x, y, lane.w, CURVE)));
            if curve.is_some() {
                y += CURVE;
            }
            out.push(Place { row, lane, curve });
        }
        out
    }

    pub(super) fn draw_mix(&mut self, cx: &mut Cx, c: &mut Canvas) {
        c.rect(Rect::new(-2000.0, MAIN.y, 5920.0, MAIN.h), 0.0, rgb(0x120d14));
        self.mix.tip = None;
        let view = self.view(c);
        if !std::mem::replace(&mut self.mix.fitted, true) {
            self.fit_view(view.lanes.w);
            self.guard_moves();
        }
        self.follow(&view);
        self.draw_mix_toolbar(cx, c, &view);
        self.draw_cards(cx, c);

        // The guide is above the rows and takes their clicks.
        let blocked = cx.desk.blocked;
        cx.desk.blocked |= self.over_guide(cx) && self.mix.drag.is_none();
        let view = self.view(c);
        let mix = self.mixture().into_owned();
        self.mix.selection.retain(|&id| mix.clip(id).is_some());
        let places = self.places(&mix, &view);
        let rows =
            Rect::new(view.lanes.x - HEADER, view.lanes.y + FADER, view.lanes.w + HEADER, FLOOR - view.lanes.y - FADER);
        c.rect(view.lanes, 0.0, look::WELL);
        c.scope(|c| {
            c.clip(Rect::new(view.lanes.x, RULER.y, view.lanes.w, FLOOR - RULER.y));
            self.draw_ruler(cx, c, &view);
        });
        c.scope(|c| {
            c.clip(rows);
            for p in &places {
                c.scope(|c| {
                    c.clip(Rect::new(view.lanes.x, rows.y, view.lanes.w, rows.h));
                    self.draw_row(cx, c, &view, &mix, p);
                    if let Some((knob, r)) = p.curve {
                        self.draw_curve(cx, c, &view, &mix.rows[p.row], knob, r);
                    }
                });
                self.draw_header(cx, c, &mix, p, rows);
            }
            self.draw_hand(cx, c, &view, &mix, &places);
        });
        self.draw_fader_lane(cx, c, &view);
        self.draw_ends(cx, c, &view, &mix);
        let now = view.x(self.doc.project().song.tempo.ticks(self.transport.at()));
        if (view.lanes.x..=view.lanes.right()).contains(&now) {
            c.rect(
                Rect::new(now - 1.5, RULER.y, 3.0, FLOOR - RULER.y),
                0.0,
                Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.3)),
            );
        }
        if !self.use_ends(cx, &view, &mix) {
            self.use_ruler(cx, &view);
        }
        self.use_hands(cx, &view, &mix, &places, rows);
        self.move_view(cx, &view, &places, rows);
        cx.desk.blocked = blocked;
        self.mix_keys(cx, &view);
        self.take_samples(cx);
        self.draw_guide(cx, c);
        if let Some((r, words)) = self.mix.tip.take() {
            parts::hint(c, cx, r, &words);
        }
    }

    /// Scrolls with the playhead unless the user scrolled away.
    fn follow(&mut self, view: &View) {
        let at = self.doc.project().song.tempo.ticks(self.transport.at());
        let shown = (view.lanes.w / view.zoom) as f64;
        let place = (at - view.left) / shown;
        if self.transport.playing() && self.mix.following && self.mix.drag.is_none() && !(0.0..0.92).contains(&place) {
            self.mix.left = at - shown * 0.08;
        }
        self.mix.following = (0.0..0.93).contains(&((at - self.mix.left) / shown)) || !self.transport.playing();
    }

    fn draw_ruler(&self, cx: &mut Cx, c: &mut Canvas, view: &View) {
        let r = view.lanes;
        c.rect(Rect::new(r.x, RULER.y, r.w, RULER.h), 0.0, rgb(0x211925));
        let step = self.mix_step();
        let end = self.mix_ends().1;
        let first = (view.tick(r.x).max(0.0) / step as f64).ceil() as Tick * step;
        // Bar numbers need more room than lines.
        let numbers =
            [1, 4, 8, 16, 32, 64].into_iter().find(|n| (n * BAR) as f32 * view.zoom > 52.0).unwrap_or(128) * BAR;
        for t in (first..=view.tick(r.right()).min(end) as Tick).step_by(step as usize) {
            let x = view.x(t as f64);
            let bar = t % BAR == 0;
            let strong = if t % numbers == 0 {
                0.26
            } else if bar {
                0.13
            } else {
                0.06
            };
            c.rect(Rect::new(x - 0.75, r.y, 1.5, r.h), 0.0, rgba(0xffffff, strong));
            if bar && t % numbers == 0 {
                c.rect(Rect::new(x - 0.75, RULER.y, 1.5, RULER.h), 0.0, rgba(0xffffff, 0.4));
                c.text(
                    &mut cx.fonts,
                    Face::Regular,
                    &(t / BAR + 1).to_string(),
                    vec2(x + 6.0, RULER.y + 20.0),
                    18.0,
                    Align::Left,
                    look::DUST,
                );
            }
        }
    }

    fn use_ruler(&mut self, cx: &mut Cx, view: &View) {
        let r = Rect::new(view.lanes.x, RULER.y, view.lanes.w, RULER.h);
        let t = cx.desk.touch(Id::new("mix ruler"), r);
        if t.hover {
            cx.desk.cursor = Cursor::Hand;
        }
        if t.started || t.held {
            let tick = self.snap_mix(cx, view.tick(cx.desk.pointer.x));
            let to = self.tempo().seconds(tick);
            if (to - self.transport.at()).abs() > 1e-6 && (t.started || !self.transport.playing()) {
                self.transport.seek(cx, to);
            }
        }
    }

    fn move_view(&mut self, cx: &mut Cx, view: &View, places: &[Place], rows: Rect) {
        let height = places.last().map_or(0.0, |p| p.curve.map_or(p.lane, |c| c.1).bottom() - rows.y + self.mix.top);
        let hidden = (height - rows.h).max(0.0);
        let area = Rect::new(rows.x, RULER.y, rows.w, FLOOR - RULER.y);
        if !cx.desk.mods.ctrl && cx.desk.over(area) {
            let notches = cx.desk.wheel_over(area);
            let head = cx.desk.pointer.x < view.lanes.x;
            if cx.desk.mods.alt {
                self.zoom_mix(cx.desk.pointer.x, view, 1.25f32.powf(notches));
            } else if cx.desk.mods.shift || head {
                self.mix.top -= notches * ROW * 0.75;
            } else {
                self.mix.left -= (notches * view.lanes.w * 0.12 / view.zoom) as f64;
            }
        }
        self.mix.top = self.mix.top.clamp(0.0, hidden);
        let (from, to) = self.mix_ends();
        let shown = (view.lanes.w / self.mix.zoom) as f64;
        self.mix.left = self.mix.left.clamp(from.min(to - shown * 0.5), (to - shown * 0.2).max(from));
    }

    /// Zooms around `x`.
    fn zoom_mix(&mut self, x: f32, view: &View, by: f32) {
        let at = view.tick(x);
        let (from, to) = self.mix_ends();
        self.mix.zoom = (self.mix.zoom * by).clamp((view.lanes.w as f64 * 0.5 / (to - from)) as f32, 2.0);
        self.mix.left = at - ((x - view.lanes.x) / self.mix.zoom) as f64;
    }

    fn row_name(&self, mix: &Mix, row: &Row) -> String {
        match row.of {
            Some(v) => format!("{} {}", ["A", "B"][v.song.min(1)], v.part.name()),
            None if self.doc.project().mix.is_none() => {
                row.clips.first().map_or(String::new(), |c| self.sound_name(mix, c.sound))
            }
            None => "Samples".into(),
        }
    }

    fn sound_name(&self, mix: &Mix, sound: Sound) -> String {
        match sound {
            Sound::Sample(i) => mix.samples.get(i).map(|s| s.name.clone()).unwrap_or_default(),
            Sound::Song(v) => {
                let title = self.doc.project().sources.get(v.song).map(|s| s.title.as_str()).filter(|t| !t.is_empty());
                let song = title.unwrap_or(["Song A", "Song B"][v.song.min(1)]);
                if v.part == djc_edit::mix::Part::Full {
                    song.into()
                } else {
                    format!("{song}: {}", v.part.name().to_lowercase())
                }
            }
        }
    }

    fn mix_keys(&mut self, cx: &mut Cx, view: &View) {
        if cx.desk.typing() {
            return;
        }
        for (key, tool) in [('1', Tool::Select), ('2', Tool::Slice)] {
            if cx.desk.take(Key::Char(key), Mods::NONE) {
                self.mix.tool = tool;
            }
        }
        for act in toolbar::Act::ALL {
            if act.keys().iter().any(|&(k, m)| cx.desk.take(k, m)) {
                self.act_mix(cx, act, view);
            }
        }
        self.end_keys(cx);
        if self.mix.pulling.is_some() && cx.desk.take(Key::Escape, Mods::NONE) {
            self.drop_pull();
        } else if self.mix.drag.is_some() && cx.desk.take(Key::Escape, Mods::NONE) {
            self.drop_drag();
        } else if !self.mix.selection.is_empty() && cx.desk.take(Key::Escape, Mods::NONE) {
            self.mix.selection.clear();
        }
    }

    /// For captures and tests.
    pub fn show_mix(&mut self, cx: &mut Cx, guide: bool, timing: Option<usize>, curves: bool) {
        // Stems may add rows, so update first.
        self.update_sound(cx, 0.0);
        self.mix.guide = guide;
        if let Some(song) = timing {
            self.open_timing(song);
        }
        if curves {
            let ids: Vec<u32> = self.mixture().rows.iter().take(2).map(|r| r.id).collect();
            self.mix.curves = ids.into_iter().zip([Knob::Volume, Knob::Filter]).collect();
        }
    }
}
