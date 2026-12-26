//! Compose toolbar: tools, actions, and the options of the current tool.

use super::art;
use super::tools::{Kind, STROKES};
use super::{Editor, MAIN};
use crate::app::Cx;
use crate::widgets::{Look, button, text};
use crate::{look, theme};
use djc_core::{Effect, EffectZone, FaderPos, Lane, Note, NoteKind, PPQ, ScratchDir, Tick};
use djc_edit::notes::{self, Clip, Edit, Mistake, Stroke};
use djc_ui::{Align, Canvas, Color, Face, Fonts, Key, Mods, Paint, Rect, ShapeKind, Vec2, icon, rgb, rgba, vec2};

const AT: Rect = Rect::new(30.0, MAIN.y + 18.0, 206.0, 690.0);
const TOOL: f32 = 40.0;
const OPTIONS: f32 = 210.0;
/// Wider, for the names of the effects.
const EFFECT_OPTIONS: f32 = 290.0;
const GAP: f32 = 6.0;
const CELL: f32 = (AT.w - 16.0 - 3.0 * GAP) / 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Act {
    Undo,
    Redo,
    All,
    Mirror,
    Copy,
    Paste,
    Duplicate,
    Delete,
}

struct Action {
    act: Act,
    tip: &'static str,
    keys: &'static [(Key, Mods)],
}

const ACTIONS: [Action; 8] = [
    // The shortcuts of these two work in every tab and are handled in `mod.rs`.
    Action { act: Act::Undo, tip: "Undo (Ctrl + Z)", keys: &[] },
    Action { act: Act::Redo, tip: "Redo (Ctrl + Y)", keys: &[] },
    Action { act: Act::All, tip: "Select everything (Ctrl + A)", keys: &[(Key::Char('a'), Mods::CTRL)] },
    Action { act: Act::Mirror, tip: "Swap green and blue (M)", keys: &[(Key::Char('m'), Mods::NONE)] },
    Action { act: Act::Copy, tip: "Copy (Ctrl + C)", keys: &[(Key::Char('c'), Mods::CTRL)] },
    Action { act: Act::Paste, tip: "Paste at the playhead (Ctrl + V)", keys: &[(Key::Char('v'), Mods::CTRL)] },
    Action { act: Act::Duplicate, tip: "Repeat after itself (Ctrl + D)", keys: &[(Key::Char('d'), Mods::CTRL)] },
    Action {
        act: Act::Delete,
        tip: "Delete (Del, or right-click a note)",
        keys: &[(Key::Delete, Mods::NONE), (Key::Backspace, Mods::NONE)],
    },
];

impl Editor {
    pub(super) fn draw_toolbar(&mut self, cx: &mut Cx, c: &mut Canvas) {
        c.rect(AT, 0.0, look::sheet().stroke(1.5, look::LINE).shadow(0.0, 6.0, 24.0, rgba(0, 0.7)));
        let x = AT.x + 8.0;
        let mut y = AT.y + 8.0;
        let mut beside = y;
        let options = matches!(self.compose.kind, Kind::Scratch | Kind::Crossfade | Kind::Spike | Kind::Effects)
            || self.selected_scratch().is_some()
            || self.selected_zone().is_some();
        for kind in Kind::ALL {
            let r = Rect::new(x, y, AT.w - 16.0, TOOL);
            let on = kind == self.compose.kind;
            if button(c, cx, ("tool", kind), r, "", if on { Look::On } else { Look::Plain }) {
                self.compose.choose(kind);
            }
            tool_icon(c, &mut cx.fonts, kind, vec2(r.x + 30.0, r.center().y));
            text(c, cx, r.x + 58.0, r.center().y + 7.0, 20.0, look::CREAM, kind.name());
            c.text(
                &mut cx.fonts,
                Face::Regular,
                &kind.key().to_string(),
                vec2(r.right() - 6.0, r.y + 16.0),
                15.0,
                Align::Right,
                rgba(0xffffff, 0.5),
            );
            if cx.desk.over(r) {
                // Keep the tooltip clear of the options.
                let wide = self.compose.kind == Kind::Effects || self.selected_zone().is_some();
                let beside = if options { r.w + 12.0 + if wide { EFFECT_OPTIONS } else { OPTIONS } } else { r.w };
                self.tip_beside(cx, r, Rect { w: beside, ..r }, kind.tip());
            }
            if on {
                beside = y;
            }
            y += TOOL + GAP;
        }
        y += 8.0;
        for (i, a) in ACTIONS.iter().enumerate() {
            let r = Rect::new(x + (i % 4) as f32 * (CELL + GAP), y + (i / 4) as f32 * (CELL + GAP), CELL, CELL);
            let usable = self.can(a.act);
            if button(c, cx, ("act", a.act), r, "", if usable { Look::Plain } else { Look::Off }) && usable {
                self.act(cx, a.act);
            }
            act_icon(c, a.act, r.center(), if usable { look::CREAM } else { rgb(0x5d505d) });
            self.tip(cx, r, a.tip);
        }
        y += 2.0 * (CELL + GAP) + 8.0;
        self.draw_steps(cx, c, x, y);
        y += CELL + GAP;
        let r = Rect::new(x, y, AT.w - 16.0, 40.0);
        if button(c, cx, "hit sounds", r, "Hit sounds", if self.compose.hit_sounds { Look::On } else { Look::Plain }) {
            self.compose.hit_sounds ^= true;
        }
        self.draw_options(cx, c, AT.right() + 10.0, beside);
        self.draw_zoom(cx, c);
    }

    /// The way into assisted mapping, below the tools.
    pub(super) fn draw_help(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let r = Rect::new(AT.x, AT.bottom() + 14.0, AT.w, 60.0);
        if button(c, cx, "assist", r, "ASSIST", Look::Main) {
            self.start_assist(cx);
        }
        c.text(
            &mut cx.fonts,
            Face::Regular,
            "A",
            vec2(r.right() - 14.0, r.y + 18.0),
            15.0,
            Align::Right,
            rgba(0xffffff, 0.8),
        );
        self.tip(cx, r, "Assisted mapping (A)");
    }

    /// Buttons that step the playhead, as the wheel does.
    fn draw_steps(&mut self, cx: &mut Cx, c: &mut Canvas, x: f32, y: f32) {
        let bar = super::strip::per_beat(self.transport.snap) * 4;
        let list = [
            (-bar, "Back a bar (Page Up)"),
            (-1, "Back one step (Left, or the wheel)"),
            (1, "On one step (Right, or the wheel)"),
            (bar, "On a bar (Page Down)"),
        ];
        for (i, (steps, tip)) in list.into_iter().enumerate() {
            let r = Rect::new(x + i as f32 * (CELL + GAP), y, CELL, 36.0);
            if button(c, cx, ("step", i), r, "", Look::Plain) {
                let tempo = self.tempo();
                self.transport.step(cx, &tempo, steps);
            }
            let (way, p) = (steps.signum() as f32, r.center());
            c.scope(|c| {
                c.scale_at(p, way, 1.0);
                c.shape(ShapeKind::Triangle, Rect::centered(p, 13.0, 15.0), 0.0, [0.0; 4], look::CREAM);
                if steps.abs() > 1 {
                    c.rect(Rect::new(p.x + 8.0, p.y - 7.5, 3.0, 15.0), 0.0, look::CREAM);
                }
            });
            self.tip(cx, r, tip);
        }
    }

    fn draw_zoom(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let y = super::strip::AREA.y + 3.0;
        for (i, (name, by)) in [("–", 1.0 / 1.3), ("+", 1.3)].into_iter().enumerate() {
            let r = Rect::new(super::strip::AREA.x + 8.0 + i as f32 * 48.0, y, 44.0, 22.0);
            let pressed = button(c, cx, ("zoom", i), r, "", Look::Plain);
            c.text(&mut cx.fonts, Face::Bold, name, r.center() + vec2(0.0, 7.0), 21.0, Align::Center, look::CREAM);
            if pressed {
                self.compose.zoom =
                    (self.compose.zoom * by).clamp(*super::strip::ZOOM.start(), *super::strip::ZOOM.end());
            }
            self.tip(cx, r, "Zoom (Alt + wheel)");
        }
    }

    /// For the current tool, or for the selected scratches or effect zones.
    fn draw_options(&mut self, cx: &mut Cx, c: &mut Canvas, x: f32, y: f32) {
        const W: f32 = OPTIONS;
        let picked = self.compose.kind == Kind::Select;
        let chosen = if picked { self.selected_scratch() } else { None };
        let panel = |c: &mut Canvas, h: f32| {
            c.rect(
                Rect::new(x, y, W, h),
                0.0,
                look::sheet().stroke(1.5, look::LINE).shadow(0.0, 6.0, 20.0, rgba(0, 0.7)),
            )
        };
        let inner = x + 10.0;
        let third = (W - 20.0 - 2.0 * GAP) / 3.0;
        if self.compose.kind == Kind::Scratch || chosen.is_some() {
            let (dir, stroke) = chosen.unwrap_or((self.compose.options.dir, self.compose.options.stroke()));
            panel(c, 260.0);
            text(c, cx, inner, y + 26.0, 19.0, look::DUST, "Direction");
            let dirs = [
                (ScratchDir::Any, icon::SCRATCH, "Either way (X changes it)"),
                (ScratchDir::Up, icon::SCRATCH_UP, "Push away (X changes it)"),
                (ScratchDir::Down, icon::SCRATCH_DOWN, "Pull back (X changes it)"),
            ];
            for (i, (d, sign, tip)) in dirs.into_iter().enumerate() {
                let r = Rect::new(inner + i as f32 * (third + GAP), y + 36.0, third, 46.0);
                if button(c, cx, ("dir", i), r, "", if d == dir { Look::On } else { Look::Plain }) {
                    self.set_scratch(picked, Some(d), None);
                }
                c.text(
                    &mut cx.fonts,
                    Face::Digits,
                    &sign.to_string(),
                    r.center() + vec2(0.0, 13.0),
                    26.0,
                    Align::Center,
                    Color::WHITE,
                );
                self.tip(cx, r, tip);
            }
            text(c, cx, inner, y + 112.0, 19.0, look::DUST, "A stroke every");
            for (i, (per, name)) in STROKES.into_iter().enumerate() {
                let r =
                    Rect::new(inner + (i % 3) as f32 * (third + GAP), y + 122.0 + (i / 3) as f32 * 42.0, third, 36.0);
                if button(
                    c,
                    cx,
                    ("stroke", i),
                    r,
                    name,
                    if stroke == Stroke::Every(PPQ / per) { Look::On } else { Look::Plain },
                ) {
                    self.set_scratch(picked, None, Some(Stroke::Every(PPQ / per)));
                }
                self.tip(cx, r, "Part of a beat (the wheel, while dragging)");
            }
            let r = Rect::new(inner, y + 212.0, W - 20.0, 38.0);
            let look = if stroke == Stroke::Long { Look::On } else { Look::Plain };
            if button(c, cx, "long stroke", r, "One long stroke", look) {
                self.set_scratch(picked, None, Some(Stroke::Long));
            }
            self.tip(cx, r, "Push or pull slowly until the end");
        } else if matches!(self.compose.kind, Kind::Crossfade | Kind::Spike) {
            panel(c, 187.0);
            let sides = [
                (None, "Where I click"),
                (Some(FaderPos::Left), "Left: green"),
                (Some(FaderPos::Center), "Middle: both"),
                (Some(FaderPos::Right), "Right: blue"),
            ];
            for (i, (side, name)) in sides.into_iter().enumerate() {
                let r = Rect::new(inner, y + 10.0 + i as f32 * 43.0, W - 20.0, 38.0);
                if button(
                    c,
                    cx,
                    ("side", i),
                    r,
                    name,
                    if self.compose.options.side == side { Look::On } else { Look::Plain },
                ) {
                    self.compose.options.side = side;
                }
            }
        } else if self.compose.kind == Kind::Effects || (picked && self.selected_zone().is_some()) {
            // Move up if the list would reach the strip.
            let y = y.min(AT.bottom() - 348.0);
            let o = &self.compose.options;
            let (effect, on) = self.selected_zone().filter(|_| picked).map_or((o.effect, o.on), |z| (z.effect, z.lane));
            c.rect(
                Rect::new(x, y, EFFECT_OPTIONS, 348.0),
                0.0,
                look::sheet().stroke(1.5, look::LINE).shadow(0.0, 6.0, 20.0, rgba(0, 0.7)),
            );
            let half = (EFFECT_OPTIONS - 20.0 - GAP) / 2.0;
            for (i, e) in Effect::ALL.into_iter().enumerate() {
                let r = Rect::new(inner + (i % 2) as f32 * (half + GAP), y + 10.0 + (i / 2) as f32 * 42.0, half, 36.0);
                if button(c, cx, ("effect", i), r, e.name(), if e == effect { Look::On } else { Look::Plain }) {
                    self.set_zone(picked, Some(e), None);
                }
                self.tip(cx, r, effect_tip(e));
            }
            text(c, cx, inner, y + 250.0, 19.0, look::DUST, "Lane");
            let lanes = [
                (None, "Everything"),
                (Some(Lane::Green), "Green"),
                (Some(Lane::Red), "Red"),
                (Some(Lane::Blue), "Blue"),
            ];
            for (i, (lane, name)) in lanes.into_iter().enumerate() {
                let r = Rect::new(inner + (i % 2) as f32 * (half + GAP), y + 260.0 + (i / 2) as f32 * 42.0, half, 36.0);
                if button(c, cx, ("effect lane", i), r, name, if lane == on { Look::On } else { Look::Plain }) {
                    self.set_zone(picked, None, Some(lane));
                }
            }
        }
    }

    fn selected_zone(&self) -> Option<EffectZone> {
        let chart = self.chart()?;
        notes::part(&chart, &self.compose.selection).effects.first().copied()
    }

    /// Changes the selected zones, or the options for new ones.
    pub(super) fn set_zone(&mut self, selected: bool, effect: Option<Effect>, on: Option<Option<Lane>>) {
        let o = &mut self.compose.options;
        (o.effect, o.on) = (effect.unwrap_or(o.effect), on.unwrap_or(o.on));
        let Some(chart) = self.chart().filter(|_| selected) else { return };
        let next = notes::retune(&chart, &self.compose.selection, effect, on);
        self.write("Change effect", next);
    }

    /// Tooltips are drawn last, over everything.
    fn tip(&mut self, cx: &Cx, r: Rect, words: &str) {
        self.tip_beside(cx, r, r, words);
    }
    fn tip_beside(&mut self, cx: &Cx, r: Rect, beside: Rect, words: &str) {
        if cx.desk.over(r) && cx.desk.still > 0.35 && !self.compose.dragging() {
            self.compose.tip = Some((beside, words.into()));
        }
    }

    /// Of the first selected scratch.
    fn selected_scratch(&self) -> Option<(ScratchDir, Stroke)> {
        let chart = self.chart()?;
        notes::part(&chart, &self.compose.selection).notes.iter().find_map(|n| notes::style(n.kind))
    }

    /// Changes the selected scratches, or the options for new ones.
    fn set_scratch(&mut self, selected: bool, dir: Option<ScratchDir>, stroke: Option<Stroke>) {
        self.compose.options.set(dir, stroke);
        let Some(chart) = self.chart().filter(|_| selected) else { return };
        let edit = notes::restyle(&chart, &self.compose.selection, dir, stroke);
        self.finish("Change scratch", edit.map_err(|r| r.why));
    }

    fn can(&self, act: Act) -> bool {
        match act {
            Act::Undo => self.doc.can_undo().is_some(),
            Act::Redo => self.doc.can_redo().is_some(),
            Act::All => true,
            Act::Paste => !self.compose.clip.is_empty(),
            Act::Mirror | Act::Copy | Act::Duplicate | Act::Delete => !self.compose.selection.is_empty(),
        }
    }

    pub(super) fn toolbar_keys(&mut self, cx: &mut Cx) {
        for a in &ACTIONS {
            let pressed = a.keys.iter().any(|&(key, mods)| cx.desk.take(key, mods));
            if pressed && self.can(a.act) {
                self.act(cx, a.act);
            }
        }
        if cx.desk.take(Key::Char('x'), Mods::NONE) {
            match self.selected_scratch() {
                Some((dir, stroke)) => {
                    self.compose.options.set(Some(dir), Some(stroke));
                    self.compose.options.turn();
                    self.set_scratch(true, Some(self.compose.options.dir), None);
                }
                None => self.compose.options.turn(),
            }
        }
    }

    fn act(&mut self, cx: &mut Cx, act: Act) {
        self.compose.cancel();
        let Some(chart) = self.chart() else { return };
        let step = self.grid(cx).step;
        match act {
            Act::Undo => self.undo(cx, true),
            Act::Redo => self.undo(cx, false),
            Act::All => {
                self.compose.choose(Kind::Select);
                self.compose.selection = notes::everything(&chart);
            }
            Act::Mirror => {
                self.finish("Swap green and blue", notes::mirror(&chart, &self.compose.selection).map_err(|r| r.why))
            }
            Act::Copy => {
                if let Some((clip, _)) = notes::copy(&chart, &self.compose.selection) {
                    self.compose.clip = clip;
                    self.tell(format!("Copied {}", self.compose.selection.len()), look::DUST);
                }
            }
            Act::Paste => {
                let playhead = self.tempo().ticks(self.transport.at());
                let clip = self.compose.clip.clone();
                self.paste("Paste", &clip, ((playhead / step as f64).round() as Tick * step).max(0));
            }
            Act::Duplicate => {
                if let Some((clip, from)) = notes::copy(&chart, &self.compose.selection) {
                    self.paste("Duplicate", &clip, from + clip.period(step));
                }
            }
            Act::Delete => {
                self.write("Delete", notes::remove(&chart, &self.compose.selection));
                self.compose.selection.clear();
            }
        }
    }

    fn paste(&mut self, what: &str, clip: &Clip, at: Tick) {
        let Some(chart) = self.chart() else { return };
        let (edit, refused) = notes::paste(&chart, clip, at);
        if let Some((n, why)) = refused {
            let words = format!("{n} left out: {}", why.words().to_lowercase());
            self.tell(words, if edit.items.is_empty() { theme::RED } else { look::ACID });
        }
        if !edit.items.is_empty() {
            // So that the pasted notes can be dragged.
            self.compose.choose(Kind::Select);
            self.finish(what, Ok(edit));
        }
    }

    fn finish(&mut self, what: &str, edit: Result<Edit, Mistake>) {
        match edit {
            Ok(edit) => {
                self.write(what, edit.chart);
                self.compose.selection = edit.items;
            }
            Err(why) => self.tell(why.words(), theme::RED),
        }
    }
}

fn tool_icon(c: &mut Canvas, fonts: &mut Fonts, kind: Kind, at: Vec2) {
    const R: f32 = 12.0;
    let sample = |c: &mut Canvas, fonts: &mut Fonts, lane, kind: NoteKind| {
        // Long notes are drawn 26 units wide.
        let x_of = |t: Tick| {
            at.x - if kind == NoteKind::Tap { 0.0 } else { 11.0 } + 26.0 * t as f32 / kind.len().max(1) as f32
        };
        art::note(c, fonts, &Note { tick: 0, lane, kind }, false, x_of, at.y, R);
    };
    match kind {
        Kind::Select => {
            let tip = at + vec2(-7.0, -12.0);
            for (a, b) in [
                ((0.0, 0.0), (0.0, 20.0)),
                ((0.0, 0.0), (14.0, 14.0)),
                ((0.0, 20.0), (5.0, 15.0)),
                ((5.0, 15.0), (14.0, 14.0)),
                ((5.0, 15.0), (9.0, 23.0)),
            ] {
                c.line(tip + Vec2::from(a), tip + Vec2::from(b), 2.6, look::CREAM);
            }
        }
        Kind::Tap => sample(c, fonts, Lane::Green, NoteKind::Tap),
        Kind::Hold => sample(c, fonts, Lane::Red, NoteKind::Hold { len: PPQ }),
        Kind::Scratch => {
            sample(c, fonts, Lane::Blue, NoteKind::Scratch { len: PPQ, step: PPQ / 2, dir: ScratchDir::Any })
        }
        Kind::Freestyle => sample(c, fonts, Lane::Red, NoteKind::Freestyle { len: PPQ }),
        Kind::FreeScratch => sample(c, fonts, Lane::Green, NoteKind::FreeScratch { len: PPQ }),
        Kind::Crossfade => {
            c.rect(Rect::centered(at, 42.0, 8.0), 4.0, Paint::from(look::WELL).stroke(1.5, rgb(0x9a9a9a)));
            c.rect(
                Rect::centered(at + vec2(-12.0, 0.0), 11.0, 24.0),
                3.0,
                Paint::vertical(rgb(0xffffff), rgb(0x9a9a9a)).shadow(0.0, 2.0, 4.0, rgba(0, 0.8)),
            );
            c.rect(Rect::centered(at + vec2(-12.0, 0.0), 2.0, 16.0), 0.0, theme::GREEN);
        }
        Kind::Spike => {
            for (i, color) in [theme::GREEN, theme::BLUE].into_iter().enumerate() {
                let (way, y) = (i as f32 * 2.0 - 1.0, at.y + i as f32 * 14.0 - 7.0);
                c.line(vec2(at.x - way * 9.0, y - 7.0), vec2(at.x - way * 9.0, y + 7.0), 3.0, color);
                art::point(c, vec2(at.x - way * 8.0, y), vec2(at.x + way * 14.0, y), 11.0, color);
            }
        }
        Kind::Euphoria => {
            c.star(at, 17.0, Paint::vertical(rgb(0xffffff), rgb(0xa0a6ff)).glow(6.0, rgba(0x8090ff, 0.6)))
        }
        Kind::Effects => {
            c.circle(at, 14.0, Paint::vertical(rgb(0x52415b), rgb(0x241c27)).stroke(1.5, rgb(0x9a9a9a)));
            c.arc(at, 19.0, 3.0, -0.35, 0.55, rgb(0xf08a18));
            c.line(at, at + vec2(7.0, -8.0), 3.0, look::CREAM);
        }
    }
}

fn effect_tip(e: Effect) -> &'static str {
    match e {
        Effect::Filter => "Left takes the highs away, right takes the lows away",
        Effect::BeatRoll => "Repeats the last beat; further makes it shorter",
        Effect::BeatRollAdvance => "Repeats short pieces while the song moves on",
        Effect::Stutter => "Chops the sound into pulses; further is faster",
        Effect::Delay => "Echoes in time: half a beat to the left, three quarters to the right",
        Effect::Flanger => "A whooshing sweep",
        Effect::Wah => "A talking sound that follows the dial",
        Effect::RingMod => "Metallic, like a bell",
        Effect::Robot => "A droning machine voice that climbs with the dial",
        Effect::BitReduction => "The crunch of an old computer",
    }
}

fn act_icon(c: &mut Canvas, act: Act, at: Vec2, color: Color) {
    let line =
        |c: &mut Canvas, a: (f32, f32), b: (f32, f32)| c.line(at + Vec2::from(a), at + Vec2::from(b), 2.5, color);
    let sheet = |c: &mut Canvas, x: f32, y: f32| {
        c.rect(Rect::centered(at + vec2(x, y), 12.0, 15.0), 2.0, Paint::from(rgb(0x2c2331)).stroke(2.2, color))
    };
    match act {
        Act::Undo | Act::Redo => c.scope(|c| {
            c.scale_at(at, if act == Act::Undo { 1.0 } else { -1.0 }, 1.0);
            c.arc(at + vec2(1.0, 2.0), 10.0, 2.6, -0.2, 0.6, color);
            c.scope(|c| {
                let tip = at + vec2(-8.5, -3.0);
                c.rotate_at(tip, 2.3);
                c.shape(ShapeKind::Triangle, Rect::centered(tip, 10.0, 11.0), 0.0, [0.0; 4], color);
            });
        }),
        Act::All => {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(c, (x * 11.0, y * 11.0), (x * 5.0, y * 11.0));
                line(c, (x * 11.0, y * 11.0), (x * 11.0, y * 5.0));
            }
            c.circle(at, 4.0, color);
        }
        Act::Mirror => {
            c.circle(at + vec2(-9.0, 0.0), 5.0, if color == look::CREAM { theme::GREEN } else { color });
            c.circle(at + vec2(9.0, 0.0), 5.0, if color == look::CREAM { theme::BLUE } else { color });
            for y in [-11.0, -4.0, 3.0, 10.0] {
                line(c, (0.0, y), (0.0, y + 2.0));
            }
        }
        Act::Copy => {
            sheet(c, -3.5, -3.0);
            sheet(c, 3.5, 3.0);
        }
        Act::Paste => {
            c.rect(Rect::centered(at + vec2(0.0, 1.0), 18.0, 21.0), 2.0, Paint::from(rgb(0x2c2331)).stroke(2.2, color));
            c.rect(Rect::centered(at + vec2(0.0, -9.0), 10.0, 5.0), 1.5, color);
            line(c, (-4.0, 1.0), (4.0, 1.0));
            line(c, (-4.0, 6.0), (4.0, 6.0));
        }
        Act::Duplicate => {
            c.circle(at + vec2(-8.0, 0.0), 6.0, color);
            c.circle(at + vec2(8.0, 0.0), 5.0, Paint::none().stroke(2.2, color));
        }
        Act::Delete => {
            line(c, (-8.0, -8.0), (8.0, 8.0));
            line(c, (8.0, -8.0), (-8.0, 8.0));
        }
    }
}
