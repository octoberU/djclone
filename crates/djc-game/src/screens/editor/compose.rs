//! Compose tab: edits the chart on the highway or in the note strip below. Every tool works in both.

use super::strip::{self, Strip, per_beat};
use super::tools::{Aim, Grid, Kind, Options, Phase, Proposal, Row, Scene, find, ticks_in};
use super::{Editor, MAIN, Tab};
use crate::app::Cx;
use crate::highway::Highway;
use crate::highway::camera::TURN_RATE;
use crate::street::Spot;
use crate::widgets::{paragraph, text, tooltip};
use crate::{look, theme};
use djc_core::{Chart, CompiledSpike, FaderChange, FaderPos, Lane, PPQ, TempoMap, Tick};
use djc_edit::notes::{self, Clip, Item};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Key, Mods, MouseButton, Paint, Rect, Vec2, rgb, rgba, vec2};
use std::sync::Arc;

/// The highway is a bit larger than in the game and cut off above the horizon.
const SCALE: f32 = 1.08;
const SHOWN: Rect = Rect::new(-2000.0, MAIN.y, 5920.0, strip::AREA.y - 4.0 - MAIN.y);
const ORIGIN: Vec2 = vec2(960.0 * (1.0 - SCALE), SHOWN.y + SHOWN.h - 1180.0 * SCALE);
/// Mouse area of the highway, between the side panels.
const HANDS: Rect = Rect::new(480.0, MAIN.y, 1060.0, SHOWN.h);
/// Distance before a click becomes a drag.
const SLACK: f32 = 6.0;
/// Size of a tap on the record, radians.
const TAP: f32 = 0.0095;

#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Highway,
    Strip,
}

struct Drag {
    on: Surface,
    from: Aim,
    to: Aim,
    start: Vec2,
    moved: bool,
}

pub struct Compose {
    pub kind: Kind,
    pub options: Options,
    pub selection: Vec<Item>,
    pub clip: Clip,
    /// Layout units per second in the strip.
    pub zoom: f32,
    pub hit_sounds: bool,
    /// Song time up to which hit sounds were played.
    heard: f64,
    drag: Option<Drag>,
    /// The chart that `selection` and `wrong` belong to.
    seen: Option<Arc<Chart>>,
    /// Items that break a rule, outlined in red.
    wrong: Chart,
    /// Tooltip and the control it belongs to.
    pub tip: Option<(Rect, String)>,
}

impl Default for Compose {
    fn default() -> Self {
        Self {
            kind: Kind::Select,
            options: Options::default(),
            selection: vec![],
            clip: Clip::default(),
            zoom: 260.0,
            hit_sounds: false,
            heard: 0.0,
            drag: None,
            seen: None,
            wrong: Chart::default(),
            tip: None,
        }
    }
}

impl Compose {
    pub fn choose(&mut self, kind: Kind) {
        if self.kind != kind {
            (self.kind, self.drag) = (kind, None);
            if kind != Kind::Select {
                self.selection.clear();
            }
        }
    }
    /// Drops the drag without changing anything.
    pub fn cancel(&mut self) -> bool {
        self.drag.take().is_some()
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn look(&mut self, chart: &Arc<Chart>) {
        if self.seen.as_ref().is_some_and(|s| Arc::ptr_eq(s, chart)) {
            return;
        }
        self.selection = notes::existing(chart, std::mem::take(&mut self.selection));
        let mut sorted = Chart::clone(chart);
        sorted.normalize();
        let wrong: Vec<Item> =
            notes::mistakes(&sorted).into_iter().flat_map(|b| [Some(b.item), b.with]).flatten().collect();
        self.wrong = notes::part(&sorted, &wrong);
        self.seen = Some(chart.clone());
    }
}

/// Draws in highway canvas coordinates.
pub(super) fn on_stage(c: &mut Canvas, draw: impl FnOnce(&mut Canvas)) {
    c.scope(|c| {
        c.clip(SHOWN);
        c.translate(ORIGIN.x, ORIGIN.y);
        c.scale_at(Vec2::ZERO, SCALE, SCALE);
        draw(c);
    });
}

/// Screen to highway canvas coordinates.
fn onto_highway(p: Vec2) -> Vec2 {
    (p - ORIGIN) / SCALE
}

#[cfg(test)]
pub fn from_highway(p: Vec2) -> Vec2 {
    p * SCALE + ORIGIN
}

impl Editor {
    pub(super) fn chart(&self) -> Option<Arc<Chart>> {
        self.doc.project().charts.get(&self.difficulty).map(|s| s.chart.clone())
    }

    pub(super) fn grid(&self, cx: &Cx) -> Grid {
        Grid { step: PPQ / per_beat(self.transport.snap), free: cx.desk.mods.shift }
    }

    /// One undo step.
    pub(super) fn write(&mut self, what: &str, chart: Chart) {
        self.write_merged(what, None, chart);
    }
    pub(super) fn write_merged(&mut self, what: &str, key: Option<&str>, chart: Chart) {
        let d = self.difficulty;
        let set = |p: &mut djc_edit::Project| {
            if let Some(s) = p.charts.get_mut(&d) {
                s.chart = Arc::new(chart);
            }
        };
        match key {
            Some(key) => self.doc.edit_merged(what, key, set),
            None => self.doc.edit(what, set),
        };
    }

    pub(super) fn draw_compose(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if self.chart().is_none() {
            look::dusk(cx, c, Spot::Edit, 0.4);
            c.text(
                &mut cx.fonts,
                Face::Regular,
                "Add a difficulty at the top to start.",
                vec2(960.0, 560.0),
                32.0,
                Align::Center,
                look::DUST,
            );
            return;
        }
        if self.assist.is_some() {
            return self.draw_assist(cx, c);
        }
        self.compose.tip = None;
        self.compose_keys(cx);
        let Some(chart) = self.chart() else { return };
        self.compose.look(&chart);
        let tempo = self.tempo();
        let hand = self.hand(cx, &tempo);
        let scene = hand.map(|(phase, from, to, _)| Scene {
            chart: &chart,
            options: &self.compose.options,
            selection: &self.compose.selection,
            adding: cx.desk.mods.ctrl,
            phase,
            from,
            to,
        });
        let proposal = scene.as_ref().and_then(|s| self.compose.kind.tool().propose(s));
        if let Some(p) = &proposal {
            cx.desk.cursor = match p.touching {
                Some((_, true)) => Cursor::Sideways,
                Some(_) => Cursor::Hand,
                None => Cursor::Arrow,
            };
        }

        self.draw_highway(cx, c, &chart, &tempo, proposal.as_ref(), hand.is_some_and(|h| h.0 != Phase::Hover));
        self.draw_note_strip(cx, c, &chart, &tempo, proposal.as_ref());
        self.draw_toolbar(cx, c);
        self.draw_help(cx, c);
        self.draw_mistakes(cx, c, &tempo);
        if let Some(p) = &proposal {
            draw_words(cx, c, p);
        }
        if let Some((r, words)) = &self.compose.tip {
            tooltip(c, cx, *r, words);
        }

        if let Some((_, _, aim, _)) = hand
            && [HANDS, Strip::field()].iter().any(|r| cx.desk.pressed(MouseButton::Right, *r))
            && let Some(i) = find(&chart, &aim, self.compose.kind.tool().prefers())
        {
            self.compose.cancel();
            self.write("Delete", notes::remove(&chart, &[i]));
        } else if let (Some((.., true)), Some(p)) = (hand, proposal) {
            if let Ok(Some(edit)) = p.change {
                self.write(p.what, edit.chart);
            }
            if let Some(items) = p.select {
                self.compose.selection = items;
            }
        }
    }

    /// Phase, start, current place, and whether the button was just released.
    fn hand(&mut self, cx: &mut Cx, tempo: &TempoMap) -> Option<(Phase, Aim, Aim, bool)> {
        let at = cx.desk.pointer;
        let on_highway = cx.desk.touch(Id::new("highway"), HANDS);
        let on_strip = cx.desk.touch(Id::new("note strip"), Strip::field());
        let grid = self.grid(cx);
        let surface = if on_highway.hover { Some(Surface::Highway) } else { on_strip.hover.then_some(Surface::Strip) };
        if (on_highway.started || on_strip.started)
            && let Some(on) = surface
            && let Some(from) = self.aim(on, at, grid, tempo, cx.settings.lane_speed)
        {
            self.compose.drag = Some(Drag { on, from, to: from, start: at, moved: false });
        }
        let Some(on) = self.compose.drag.as_ref().map(|d| d.on) else {
            let aim = self.aim(surface?, at, grid, tempo, cx.settings.lane_speed)?;
            return Some((Phase::Hover, aim, aim, false));
        };
        let aim = self.aim(on, at, grid, tempo, cx.settings.lane_speed);
        let playing = self.transport.playing();
        let d = self.compose.drag.as_mut()?;
        d.to = aim.unwrap_or(d.to);
        // Scrolling the chart under a still mouse is a drag too, unless playback does the scrolling.
        d.moved |= at.distance(d.start) > SLACK || (!playing && (d.to.exact - d.from.exact).abs() > d.from.reach);
        let done = !(on_highway.held || on_strip.held);
        let hand = if d.moved { (Phase::Drag, d.from, d.to, done) } else { (Phase::Press, d.from, d.from, done) };
        if done {
            self.compose.drag = None;
        }
        Some(hand)
    }

    fn aim(&self, on: Surface, at: Vec2, grid: Grid, tempo: &TempoMap, speed: f32) -> Option<Aim> {
        if on == Surface::Strip {
            return Some(self.strip(tempo).aim(at, grid));
        }
        let (_, auto) = self.auto.as_ref()?;
        let now = self.transport.at();
        let p = onto_highway(at);
        let (time, lane) = auto.highway().locate(p, now)?;
        // Beside the lanes, use the outer lane on that side.
        let middle = auto.highway().place(Lane::Red, time, now).map_or(960.0, |m| m.x);
        let near = lane.unwrap_or(if (p.x < middle) != auto.highway().flipped { Lane::Green } else { Lane::Blue });
        Some(Aim {
            exact: tempo.ticks(time),
            grid,
            row: Row::of(near),
            lane,
            side: [FaderPos::Left, FaderPos::Center, FaderPos::Right][near.index()],
            reach: ticks_in(tempo, time, (TAP / (TURN_RATE * speed)) as f64),
            flat: false,
        })
    }

    pub(super) fn strip<'a>(&self, tempo: &'a TempoMap) -> Strip<'a> {
        Strip { tempo, now: self.transport.at(), zoom: self.compose.zoom, per_beat: per_beat(self.transport.snap) }
    }

    fn draw_highway(
        &self,
        cx: &mut Cx,
        c: &mut Canvas,
        chart: &Chart,
        tempo: &TempoMap,
        proposal: Option<&Proposal>,
        held: bool,
    ) {
        let Some((_, auto)) = &self.auto else { return };
        let (highway, now) = (auto.highway(), self.transport.at());
        if cx.settings.backdrop {
            c.stage = Some(auto.wall());
        }
        on_stage(c, |c| {
            auto.draw(c, &mut cx.fonts, now);
            self.draw_snap_lines(c, highway, tempo);
            let outline = |c: &mut Canvas, part: &Chart, color: Color| {
                for n in &part.notes {
                    highway.outline(c, n.lane, tempo.seconds(n.tick), tempo.seconds(n.tick + n.kind.len()), now, color);
                }
                flicks(chart, &part.spikes, tempo).iter().for_each(|s| highway.flick(c, s, now, Some(color)));
                for (lane, cues) in [(Lane::Green, &part.mix_green), (Lane::Blue, &part.mix_blue)] {
                    for s in cues {
                        highway.outline_cue(
                            c,
                            lane,
                            (tempo.seconds(s.tick), tempo.seconds(s.tick + s.len)),
                            now,
                            color,
                        );
                    }
                }
                for s in &part.free_fader {
                    highway.outline_mixing(c, tempo.seconds(s.tick), tempo.seconds(s.tick + s.len), now, color);
                }
            };
            outline(c, &self.compose.wrong, theme::RED);
            outline(c, &notes::part(chart, &self.compose.selection), look::ACID);
            let Some(p) = proposal else { return };
            outline(c, &notes::part(chart, p.lit()), if p.frame.is_some() { look::ACID } else { rgb(0xffffff) });
            if let Some((a, b)) = &p.frame {
                let (from, to) = (tempo.seconds_f(a.exact.min(b.exact)), tempo.seconds_f(a.exact.max(b.exact)));
                c.scope(|c| {
                    c.fade(0.35);
                    for lane in
                        Lane::ALL.into_iter().filter(|&l| (a.row.min(b.row)..=a.row.max(b.row)).contains(&Row::of(l)))
                    {
                        highway.outline(c, lane, from, to, now, look::ACID);
                    }
                });
            }
            let (part, refused) = proposed(p);
            for n in &part.notes {
                let one = Chart { notes: vec![*n], ..Default::default() };
                if let Ok(k) = one.compile(tempo) {
                    k.notes.iter().for_each(|n| {
                        highway.ghost(
                            c,
                            n,
                            now,
                            if refused {
                                0.35
                            } else if held {
                                0.9
                            } else {
                                0.6
                            },
                        )
                    });
                }
            }
            for s in flicks(chart, &part.spikes, tempo) {
                c.scope(|c| {
                    c.fade(if refused { 0.35 } else { 0.8 });
                    highway.flick(c, &s, now, None);
                });
            }
            for phrase in [notes::Phrase::Euphoria, notes::Phrase::Effects] {
                let color = if refused { theme::RED } else { super::art::phrase_color(phrase) };
                c.scope(|c| {
                    // Faint, to keep the notes inside visible.
                    c.fade(0.4);
                    for s in phrase.of(&part) {
                        Lane::ALL.iter().for_each(|&l| {
                            highway.outline(c, l, tempo.seconds(s.tick), tempo.seconds(s.tick + s.len), now, color)
                        });
                    }
                });
            }
            if refused {
                outline(c, &part, theme::RED);
            } else {
                let mixing = Chart {
                    free_fader: part.free_fader.clone(),
                    mix_green: part.mix_green.clone(),
                    mix_blue: part.mix_blue.clone(),
                    ..Default::default()
                };
                outline(c, &mixing, super::art::phrase_color(notes::Phrase::Mixing));
            }
            if let (Ok(Some(edit)), Some(first)) = (&p.change, part.fader.first()) {
                draw_fade(c, &edit.chart, first.tick, part.fader.get(1).map(|f| f.tick), tempo, highway, now);
            }
        });
    }

    /// Snap lines across the lanes.
    fn draw_snap_lines(&self, c: &mut Canvas, highway: &Highway, tempo: &TempoMap) {
        let (now, per) = (self.transport.at(), per_beat(self.transport.snap));
        let step = PPQ / per;
        let first = (tempo.ticks(now) / step as f64).ceil().max(0.0) as i32;
        for n in first.. {
            let t = tempo.seconds(n * step);
            let (Some(a), Some(b)) = (highway.place(Lane::Green, t, now), highway.place(Lane::Blue, t, now)) else {
                break;
            };
            // Fade out where they get too close together.
            let far = ((a.distance(b) - 110.0) / 160.0).clamp(0.0, 1.0);
            let out = (b - a) * 0.22;
            c.line(a - out, b + out, 2.0, super::art::beat_color(n, per).fade(0.42 * far));
        }
    }

    fn draw_note_strip(
        &mut self,
        cx: &mut Cx,
        c: &mut Canvas,
        chart: &Chart,
        tempo: &TempoMap,
        proposal: Option<&Proposal>,
    ) {
        let strip = self.strip(tempo);
        strip.draw(cx, c, chart, self.waves.as_ref().map(|w| &w.all));
        strip.outline(c, &self.compose.wrong, theme::RED);
        strip.outline(c, &notes::part(chart, &self.compose.selection), look::ACID);
        if let Some(p) = proposal {
            strip.outline(c, &notes::part(chart, p.lit()), if p.frame.is_some() { look::ACID } else { rgb(0xffffff) });
            if let Some((a, b)) = &p.frame {
                strip.frame(c, a, b);
            }
            let (part, refused) = proposed(p);
            let fader = p
                .change
                .as_ref()
                .ok()
                .and_then(|e| e.as_ref())
                .filter(|_| !(part.fader.is_empty() && part.spikes.is_empty()))
                .map(|e| &e.chart);
            strip.ghost(cx, c, &part, fader, if refused { 0.4 } else { 0.7 });
            if refused {
                strip.outline(c, &part, theme::RED);
            }
        }
        let t = cx.desk.touch(Id::new("ruler"), Strip::ruler());
        if t.hover {
            cx.desk.cursor = Cursor::Hand;
        }
        if t.clicked {
            let to = strip.time(cx.desk.pointer.x);
            self.transport.seek(cx, to);
        }
    }

    /// Buttons at the edge that jump to the problem.
    fn draw_mistakes(&mut self, cx: &mut Cx, c: &mut Canvas, tempo: &TempoMap) {
        const AT: Rect = Rect::new(1574.0, 98.0, 316.0, 400.0);
        let name = format!("{}: ", self.difficulty.name());
        let here: Vec<_> =
            self.problems.1.iter().filter(|p| p.at.as_ref().is_none_or(|a| a.0 == self.difficulty)).cloned().collect();
        let mut y = AT.y + 16.0;
        let from = c.vertices.len();
        let board = |c: &mut Canvas, bottom: f32| {
            let r = Rect::new(AT.x - 16.0, AT.y - 10.0, AT.w + 16.0, bottom - AT.y + 10.0);
            c.beneath(from, |c| {
                c.rect(r, 2.0, look::sheet().stroke(1.5, look::LINE).shadow(0.0, 4.0, 16.0, rgba(0, 0.6)))
            });
        };
        if here.is_empty() {
            c.circle(vec2(AT.x + 6.0, y - 6.0), 5.0, theme::GREEN);
            text(c, cx, AT.x + 22.0, y, 20.0, look::DUST, "No mistakes");
            board(c, y + 14.0);
            return;
        }
        let mut go = None;
        for (i, p) in here.iter().enumerate() {
            if y > AT.bottom() - 40.0 {
                text(c, cx, AT.x + 22.0, y, 19.0, look::DUST, &format!("and {} more", here.len() - i));
                break;
            }
            let words = p.text.strip_prefix(&name).unwrap_or(&p.text);
            // Drop the difficulty prefix and capitalize the rest.
            let words: String =
                words.chars().take(1).flat_map(char::to_uppercase).chain(words.chars().skip(1)).collect();
            let lines = cx.fonts.wrap(Face::Regular, &words, 19.0, AT.w - 34.0).len() as f32;
            let r = Rect::new(AT.x - 8.0, y - 20.0, AT.w, lines * 19.0 * 1.35 + 6.0);
            let t = cx.desk.touch(Id::new(("mistake", i)), r);
            let lit = t.hover && p.at.is_some();
            if lit {
                cx.desk.cursor = Cursor::Hand;
                c.rect(r, 4.0, rgba(0xffffff, 0.08));
            }
            c.circle(vec2(AT.x + 6.0, y - 6.0), 5.0, if p.blocks { theme::RED } else { look::ACID });
            paragraph(c, cx, AT.x + 22.0, y, AT.w - 34.0, 19.0, if lit { look::CREAM } else { rgb(0xc4b8aa) }, &words);
            if t.clicked
                && let Some((_, ticks)) = &p.at
            {
                go = Some(ticks.clone());
            }
            y += r.h + 6.0;
        }
        board(c, y.min(AT.bottom()) - 8.0);
        // Repeated clicks go through all places.
        if let Some(ticks) = go {
            let now = tempo.ticks(self.transport.at()).round() as Tick;
            let next = if ticks.contains(&now) { ticks.iter().copied().find(|&t| t > now) } else { None };
            self.transport.pause(cx);
            self.transport.seek(cx, tempo.seconds(next.unwrap_or(ticks[0])));
        }
    }

    fn compose_keys(&mut self, cx: &mut Cx) {
        let desk = &mut cx.desk;
        if desk.mods.alt {
            let notches = desk.wheel_over(MAIN);
            self.compose.zoom =
                (self.compose.zoom * 1.2f32.powf(notches)).clamp(*strip::ZOOM.start(), *strip::ZOOM.end());
        }
        if self.compose.kind == Kind::Scratch && self.compose.dragging() {
            let notches = desk.wheel_over(MAIN).round() as i32;
            self.compose.options.space(notches);
        }
        if (self.compose.dragging() || !self.compose.selection.is_empty())
            && !desk.typing()
            && desk.take(Key::Escape, Mods::NONE)
            && !self.compose.cancel()
        {
            self.compose.selection.clear();
        }
        if desk.typing() {
            return;
        }
        for kind in Kind::ALL {
            if cx.desk.take(Key::Char(kind.key()), Mods::NONE) {
                self.compose.choose(kind);
            }
        }
        self.toolbar_keys(cx);
        if cx.desk.take(Key::Char('a'), Mods::NONE) {
            self.start_assist(cx);
        }
        if !self.compose.selection.is_empty() {
            let mut take = |key| cx.desk.take_repeating(key, Mods::NONE) as i32;
            let (time, lanes) = (take(Key::Right) - take(Key::Left), take(Key::Down) - take(Key::Up));
            if (time, lanes) != (0, 0) {
                let step = self.grid(cx).step;
                self.nudge(time * step, lanes);
            }
        }
    }

    fn nudge(&mut self, by: Tick, lanes: i32) {
        let Some(chart) = self.chart() else { return };
        match notes::shift(&chart, &self.compose.selection, by, lanes) {
            Ok(edit) => {
                self.write_merged("Move", Some("nudge"), edit.chart);
                self.compose.selection = edit.items;
            }
            Err(r) => self.tell(r.why.words(), theme::RED),
        }
    }

    /// Hit sounds while playing.
    pub(super) fn play_hits(&mut self, cx: &mut Cx) {
        let info = cx.audio.info();
        // A sound started now is heard after everything already queued.
        let to = self.transport.at() + info.queued_ms / 1000.0;
        let from = std::mem::replace(&mut self.compose.heard, to);
        let on = match self.tab {
            Tab::Compose => self.compose.hit_sounds,
            Tab::View => self.view_hits,
            _ => false,
        };
        if !on || !self.transport.playing() || !(0.0..0.2).contains(&(to - from)) {
            return;
        }
        let Some((_, auto)) = &self.auto else { return };
        let due = |t: f64| t > from && t <= to;
        let notes = &auto.chart().notes;
        if auto.chart().spikes.iter().any(|s| due(s.time))
            || notes.iter().any(|n| due(n.start) || n.steps.iter().rev().skip(1).any(|&t| due(t)))
        {
            cx.play_sfx(|s| &s.tick);
        }
    }
}

/// Items the proposal adds or changes, and whether it was refused.
fn proposed(p: &Proposal) -> (Chart, bool) {
    match &p.change {
        Ok(Some(edit)) => (notes::part(&edit.chart, &edit.items), false),
        Ok(None) => (Chart::default(), false),
        Err(refused) => (refused.tried.clone(), true),
    }
}

/// Spikes in seconds, from where the crossfader is in `chart`.
fn flicks(chart: &Chart, spikes: &[FaderChange], tempo: &TempoMap) -> Vec<CompiledSpike> {
    if spikes.is_empty() {
        return vec![];
    }
    let only = Chart { fader: chart.fader.clone(), spikes: spikes.to_vec(), ..Default::default() };
    only.compile(tempo).map_or(vec![], |c| c.spikes)
}

/// Outlines the lanes heard after the crossfade at `at`.
fn draw_fade(c: &mut Canvas, chart: &Chart, at: Tick, until: Option<Tick>, tempo: &TempoMap, like: &Highway, now: f64) {
    let only = Chart { fader: chart.fader.clone(), ..Default::default() };
    let Ok(compiled) = only.compile(tempo) else { return };
    let mut highway = Highway::new(Arc::new(compiled));
    (highway.speed, highway.flipped) = (like.speed, like.flipped);
    let next = until.or(chart.fader.iter().map(|f| f.tick).find(|&t| t > at));
    // 20 s is beyond the visible part.
    let to = next.map_or(f64::MAX, |t| tempo.seconds(t)).min(now + 20.0);
    let pos = notes::fader_at(chart, at);
    for lane in Lane::ALL.into_iter().filter(|&l| l != Lane::Red && pos.lane_audible(l)) {
        highway.outline(
            c,
            lane,
            tempo.seconds(at),
            to,
            now,
            super::art::fader_color(if lane == Lane::Green { FaderPos::Left } else { FaderPos::Right }),
        );
    }
}

/// Result or refusal text beside the pointer.
fn draw_words(cx: &mut Cx, c: &mut Canvas, p: &Proposal) {
    let (words, color) = match &p.change {
        Err(refused) => (refused.why.words(), theme::RED),
        Ok(_) if p.words.is_empty() => return,
        Ok(_) => (p.words.as_str(), rgb(0x8a7b80)),
    };
    let w = cx.fonts.width(Face::Regular, words, 20.0) + 24.0;
    let at = cx.desk.pointer;
    // Above the strip, to keep its notes visible.
    let r = Rect::new(
        (at.x + 26.0).min(1890.0 - w),
        if at.y > strip::AREA.y { strip::AREA.y - 38.0 } else { at.y - 46.0 },
        w,
        32.0,
    );
    c.rect(r, 4.0, Paint::from(rgba(0x101010, 0.94)).stroke(1.5, color));
    text(c, cx, r.x + 12.0, r.y + 22.0, 20.0, look::CREAM, words);
}
