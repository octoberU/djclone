//! The screen of assisted mapping: choices on both sides of the highway, the sections and the samples below it.

use super::{Obstacle, PAGE, mini};
use crate::app::Cx;
use crate::screens::editor::{Editor, MAIN, Tab, compose};
use crate::widgets::{Look, button, card, paragraph, text, tooltip};
use crate::{look, theme};
use djc_edit::moves::Move;
use djc_ui::anim::{Ease, lerp};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Paint, Rect, ShapeKind, Vec2, rgb, rgba, vec2};

/// Seconds that the name of a move flies from its card to its section.
const FLIGHT: f32 = 0.34;
/// Until all of it has calmed down.
pub(super) const STAMP: f32 = 0.95;

const CARD: Rect = Rect::new(30.0, 88.0, 440.0, 188.0);
const GAP: f32 = 10.0;
const SECTIONS: Rect = Rect::new(30.0, 888.0, 1860.0, 110.0);
const BAR: Rect = Rect::new(30.0, 1018.0, 1860.0, 52.0);

/// Four on the left, four on the right.
fn place(slot: usize) -> Rect {
    let x = if slot < PAGE / 2 { CARD.x } else { 1920.0 - CARD.x - CARD.w };
    Rect { x, y: CARD.y + (slot % (PAGE / 2)) as f32 * (CARD.h + GAP), ..CARD }
}

/// The section `i` of `n` along the bottom.
fn cell(i: usize, n: usize) -> Rect {
    let w = (SECTIONS.w + 6.0) / n.max(1) as f32;
    // Many sections get less room between them.
    Rect::new(SECTIONS.x + i as f32 * w, SECTIONS.y, w - (w * 0.1).min(6.0), SECTIONS.h)
}

/// The sign of a key.
fn key(c: &mut Canvas, cx: &mut Cx, at: Vec2, name: &str, size: f32, color: Option<Color>) -> f32 {
    let w = (cx.fonts.width(Face::Bold, name, size) + size * 0.8).max(size * 1.55);
    let r = Rect::new(at.x, at.y - size * 0.78, w, size * 1.55);
    let (fill, ink) = color.map_or((rgb(0x3a2f40), look::CREAM), |c| (c, look::INK));
    c.rect(r, 5.0, Paint::from(fill).stroke(1.5, rgba(0xffffff, 0.25)).shadow(0.0, 2.0, 3.0, rgba(0, 0.6)));
    let at = vec2(r.center().x, r.center().y + size * 0.36);
    c.text(&mut cx.fonts, Face::Bold, name, at, size, Align::Center, ink);
    w
}

/// A triangle that points left (-1) or right (1).
fn point(c: &mut Canvas, at: Vec2, way: f32, size: f32, color: Color) {
    c.scope(|c| {
        c.scale_at(at, way, 1.0);
        c.shape(ShapeKind::Triangle, Rect::centered(at, size * 0.9, size * 1.1), 0.0, [0.0; 4], color);
    });
}

#[cfg(test)]
pub(super) fn card_at(slot: usize) -> Vec2 {
    place(slot).center()
}
#[cfg(test)]
pub(super) fn section_at(i: usize, n: usize) -> Vec2 {
    cell(i, n).center()
}

impl Editor {
    pub(in super::super) fn draw_assist(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.assist_keys(cx);
        if cx.settings.backdrop
            && let Some((_, auto)) = &self.auto
        {
            c.stage = Some(auto.wall());
        }
        if let Some((_, auto)) = &self.auto {
            let now = self.transport.at();
            compose::on_stage(c, |c| auto.draw(c, &mut cx.fonts, now));
        }
        if let Some(o) = self.obstacle() {
            return self.draw_obstacle(cx, c, &o);
        }
        if let Some(a) = &mut self.assist {
            a.tip = None;
        }
        self.draw_heading(cx, c);
        self.draw_cards_of_moves(cx, c);
        self.draw_sections(cx, c);
        self.draw_bar(cx, c);
        self.draw_stamp(cx, c);
        // Nothing else may use the wheel, which would move the playhead out of the loop.
        cx.desk.wheel_over(MAIN.grow(2000.0));
        if let Some((r, words)) = self.assist.as_ref().and_then(|a| a.tip.clone()) {
            tooltip(c, cx, r, &words);
        }
    }

    fn draw_obstacle(&mut self, cx: &mut Cx, c: &mut Canvas, o: &Obstacle) {
        let r = Rect::new(610.0, 420.0, 700.0, 236.0);
        card(c, cx, r, 30.0, "Assisted mapping", look::CREAM);
        match o {
            Obstacle::Wait(words, part) => {
                text(c, cx, r.x + 30.0, r.y + 112.0, 26.0, look::CREAM, &format!("{words}…"));
                let bar = Rect::new(r.x + 30.0, r.y + 140.0, r.w - 60.0, 10.0);
                c.rect(bar, 5.0, look::WELL);
                if *part > 0.0 {
                    c.rect(Rect { w: bar.w * part.min(1.0), ..bar }, 5.0, Paint::horizontal(look::PLUM, look::PINK));
                } else {
                    // Nobody knows how long, so it only goes back and forth.
                    let x = bar.x + (0.5 - 0.5 * (cx.clock * 2.4).cos()) * (bar.w - 120.0);
                    c.rect(Rect { x, w: 120.0, ..bar }, 5.0, Paint::horizontal(look::PLUM, look::PINK));
                }
            }
            Obstacle::Stuck(words, act) => {
                paragraph(c, cx, r.x + 30.0, r.y + 98.0, r.w - 60.0, 23.0, look::CREAM, words);
                if let Some(act) = act {
                    let b = Rect::new(r.x + 30.0, r.bottom() - 58.0, 200.0, 44.0);
                    if button(c, cx, "assist mix", b, act, Look::Main) {
                        self.stop_assist(cx);
                        self.tab = Tab::Mix;
                        return;
                    }
                }
            }
        }
        if button(
            c,
            cx,
            "assist close",
            Rect::new(r.right() - 150.0, r.bottom() - 58.0, 120.0, 44.0),
            "CLOSE",
            Look::Plain,
        ) {
            self.stop_assist(cx);
        }
    }

    /// Which section this is, over the highway.
    fn draw_heading(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some((a, spot)) = self.assist.as_ref().and_then(|a| Some((a, a.board()?.spots.get(a.here)?))) else {
            return;
        };
        let bar = |t| t / djc_edit::mix::BAR + 1;
        let words = if a.all { "ALL".into() } else { format!("{} - {}", bar(spot.at), bar(spot.end - 1)) };
        let w = cx.fonts.width(Face::Poster, &words, 34.0) + 40.0;
        c.rect(
            Rect::new(960.0 - w / 2.0, 88.0, w, 50.0),
            3.0,
            Paint::from(rgba(0x0c080b, 0.72)).stroke(1.0, look::LINE),
        );
        look::letters(c, &mut cx.fonts, &words, vec2(960.0, 126.0), 34.0, Align::Center, look::CREAM);
    }

    fn draw_cards_of_moves(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(a) = &self.assist else { return };
        let page: Vec<Move> = a.page().to_vec();
        let shown = place(0).y..place(PAGE / 2 - 1).bottom();
        let mut over = None;
        for slot in 0..page.len() {
            let r = place(slot);
            let t = cx.desk.touch(Id::new(("move", slot)), r);
            if t.hover {
                (over, cx.desk.cursor) = (Some(slot), Cursor::Hand);
            }
            // The second half of a double click would place something in the next section that nobody has heard.
            if t.clicked && t.count < 2 {
                if let Some(a) = &mut self.assist {
                    a.by_mouse = true;
                }
                self.pick(cx, slot);
            }
        }
        // Coming to a card is what plays it, so that a pointer at rest does not get in the way of the keys.
        if let Some(a) = &mut self.assist
            && a.over != over
        {
            a.over = over;
            if let Some(&what) = over.and_then(|i| page.get(i)).filter(|_| !a.all) {
                a.by_mouse = true;
                a.arm(Some(what));
            }
        }
        if over.is_some() {
            let notches =
                cx.desk.wheel_over(Rect::new(0.0, shown.start, 1920.0, shown.end - shown.start)).round() as i32;
            let used = self.assist.as_ref().and_then(|a| Some(a.board()?.make(a.here, a.armed?, a.taste).samples));
            if notches != 0
                && let Some(side) = used.and_then(|u| u.iter().position(|&u| u))
            {
                self.change_sample(cx, side, -notches);
            }
        }
        for slot in 0..self.assist.as_ref().map_or(0, |a| a.page().len()) {
            self.draw_move(cx, c, slot);
        }
    }

    fn draw_move(&mut self, cx: &mut Cx, c: &mut Canvas, slot: usize) {
        let now = self.transport.at();
        let tempo = self.tempo();
        let Some(a) = &self.assist else { return };
        let Some(&what) = a.page().get(slot) else { return };
        let index = slot + if a.more { PAGE } else { 0 };
        let (from, to) = a.span();
        let armed = a.armed == Some(what) && !a.all;
        let placed = a.placed[a.here] == Some(what);
        let playing = (armed || placed && a.armed.is_none()) && a.jump.is_none();
        let r = place(slot);
        let order = (slot % (PAGE / 2)) as f32;
        let come = |t: f32| Ease::OutCubic.at((t - 0.025 * order) / 0.2);
        let k = if cx.offline { 1.0 } else { come(a.opened) };
        let side = if slot < PAGE / 2 { -1.0 } else { 1.0 };
        // Springs up a little when it is chosen.
        let bump = if armed { 1.0 + 0.022 * (1.0 - Ease::OutElastic.at(a.tried / 0.5)) } else { 1.0 };
        let dim = if a.all { 0.45 } else { 1.0 };
        c.scope(|c| {
            c.translate(side * 26.0 * (1.0 - k), 0.0).fade(k * dim);
            c.scale_at(r.center(), bump, bump);
            let paint = if armed {
                Paint::vertical(rgb(0x3f2140), rgb(0x1f1222)).stroke(3.0, look::PINK).glow(16.0, look::PINK.fade(0.55))
            } else {
                look::sheet().stroke(1.5, if placed { theme::GREEN } else { look::LINE }).shadow(
                    0.0,
                    4.0,
                    14.0,
                    rgba(0, 0.7),
                )
            };
            c.rect(r, 4.0, paint);
            if armed {
                let brush = Rect::new(r.x + 2.0, r.y + 4.0, r.w * 0.86, 46.0);
                let drawn = Ease::OutCubic.at(if cx.offline { 1.0 } else { a.tried / 0.18 });
                look::stroke(c, brush, 3.0 + slot as f32, drawn, look::PINK, look::PLUM.fade(0.4));
            }
            let sign = if armed { Some(look::ACID) } else { placed.then_some(theme::GREEN) };
            let w = key(c, cx, vec2(r.x + 14.0, r.y + 28.0), &format!("{}", slot + 1), 21.0, sign);
            let x = r.x + 14.0 + w + 12.0;
            let name = what.name().to_uppercase();
            let paint = Paint::from(look::CREAM).shadow(1.5, 2.0, 1.0, rgba(0, 0.7));
            c.text(&mut cx.fonts, Face::Poster, &name, vec2(x, r.y + 38.0), 29.0, Align::Left, paint);
            let map = Rect::new(r.x + 12.0, r.y + 56.0, r.w - 24.0, r.h - 68.0);
            let head =
                playing.then(|| ((now - tempo.seconds(from)) / (tempo.seconds(to) - tempo.seconds(from))) as f32);
            if let Some(chart) = a.charts.get(index) {
                mini::draw(c, cx, map, chart, (from, to), head.filter(|k| (0.0..=1.0).contains(k)));
            }
        });
    }

    fn draw_sections(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let now = self.transport.at();
        let tempo = self.tempo();
        let Some(n) = self.assist.as_ref().map(|a| a.count.len()) else { return };
        let mut go = None;
        c.rect(SECTIONS.grow(8.0), 3.0, Paint::from(rgba(0x0c080b, 0.8)).stroke(1.0, look::LINE));
        for i in 0..n {
            let r = cell(i, n);
            let t = cx.desk.touch(Id::new(("section", i)), r);
            if t.hover {
                cx.desk.cursor = Cursor::Hand;
            }
            if t.clicked {
                go = Some(i);
            }
            let Some(a) = &self.assist else { return };
            let Some(board) = a.board() else { return };
            let spot = &board.spots[i];
            let (here, placed, count) = (i == a.here, a.placed[i], a.count[i]);
            // A move that is on its way lands with a bounce.
            let landed = a.stamp.as_ref().filter(|s| s.spot == i).map(|s| s.age - FLIGHT);
            let flying = landed.is_some_and(|t| t < 0.0);
            let pop = landed.filter(|t| *t >= 0.0).map_or(0.0, |t| (1.0 - t / 0.45).max(0.0));
            let mine = placed.is_some() && !flying;
            c.scope(|c| {
                c.scale_at(r.center(), 1.0 + 0.09 * pop * pop, 1.0 + 0.16 * pop * pop);
                let paint = match (mine, count > 0 && !flying) {
                    (true, _) => Paint::vertical(rgb(0x9a1c90), rgb(0x4a1248)),
                    (_, true) => Paint::vertical(rgb(0x5a5420), rgb(0x2c2912)),
                    _ => Paint::vertical(rgb(0x241c29), rgb(0x171219)),
                };
                let edge = if here {
                    look::CREAM
                } else if t.hover {
                    rgb(0x8d7b8c)
                } else {
                    look::LINE
                };
                c.rect(r, 3.0, paint.stroke(if here { 3.0 } else { 1.0 }, edge));
                // How full each bar is.
                let bars = ((spot.end - spot.at + djc_edit::mix::BAR - 1) / djc_edit::mix::BAR) as usize;
                let first: usize = board.spots[..i]
                    .iter()
                    .map(|s| ((s.end - s.at + djc_edit::mix::BAR - 1) / djc_edit::mix::BAR) as usize)
                    .sum();
                let w = (r.w - 8.0) / bars.max(1) as f32;
                for (b, e) in board.energy.iter().skip(first).take(bars).enumerate() {
                    let h = 4.0 + e * 58.0;
                    let bar = Rect::new(r.x + 4.0 + b as f32 * w, r.bottom() - 4.0 - h, (w - 2.0).max(1.0), h);
                    c.rect(bar, 1.0, rgba(0xffffff, if here { 0.30 } else { 0.17 }));
                }
                if pop > 0.0 {
                    c.rect(r, 3.0, Color::WHITE.fade(0.75 * pop));
                }
                if r.w > 80.0 {
                    let words = match placed {
                        Some(m) if !flying => m.name().to_uppercase(),
                        _ if count > 0 && !flying => "YOURS".into(),
                        _ => String::new(),
                    };
                    let (words, size) = theme::shrink(&mut cx.fonts, Face::Poster, &words, 23.0, 14.0, r.w - 16.0);
                    let paint = Paint::from(look::CREAM).shadow(1.0, 1.5, 1.0, rgba(0, 0.8));
                    c.text(&mut cx.fonts, Face::Poster, &words, vec2(r.x + 8.0, r.y + 28.0), size, Align::Left, paint);
                }
                let (from, to) = (tempo.seconds(spot.at), tempo.seconds(spot.end));
                if (from..to).contains(&now) {
                    let x = r.x + ((now - from) / (to - from)) as f32 * r.w;
                    let line = Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.4));
                    c.rect(Rect::new(x - 1.5, r.y - 4.0, 3.0, r.h + 8.0), 1.5, line);
                }
            });
        }
        if let Some(i) = go {
            self.open(cx, i);
        }
        let notches = cx.desk.wheel_over(SECTIONS).round() as i32;
        if notches != 0 {
            self.step_section(cx, -notches);
        }
    }

    /// Samples and buttons.
    fn draw_bar(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let mut x = BAR.x;
        for side in [0, 1] {
            self.draw_sample(cx, c, side, Rect::new(x, BAR.y, 330.0, BAR.h));
            x += 340.0;
        }
        let Some(a) = &self.assist else { return };
        let (as_is, all, more) = (a.armed.is_none() && !a.all, a.all, a.more);
        let fill = a.fill.as_ref().map(|f| format!("COPY {}", f.0.name().to_uppercase()));
        let on = |yes: bool| if yes { Look::On } else { Look::Plain };
        let mut list = vec![
            ("as is", "AS IT IS".to_string(), "0", 176.0, on(as_is)),
            ("more", "MORE".into(), "M", 150.0, on(more)),
            ("all", "PLAY ALL".into(), "P", 184.0, on(all)),
        ];
        if let Some(name) = fill {
            list.push(("fill", name, "F", 230.0, Look::Main));
        }
        x += 6.0;
        let mut clicked = None;
        for (id, name, sign, w, look) in list {
            let r = Rect::new(x, BAR.y, w, BAR.h);
            if button(c, cx, ("assist", id), Rect { w: w - 40.0, ..r }, &name, look) {
                clicked = Some(id);
            }
            key(c, cx, vec2(r.right() - 34.0, r.center().y - 1.0), sign, 15.0, None);
            x += w + 6.0;
        }
        // At the right end.
        let done = Rect::new(BAR.right() - 130.0, BAR.y, 130.0, BAR.h);
        if button(c, cx, "assist done", done, "DONE", Look::Plain) {
            return self.stop_assist(cx);
        }
        let shift = Rect::new(done.x - 158.0, BAR.y, 146.0, BAR.h);
        for (i, by) in [-1, 1].into_iter().enumerate() {
            let r = Rect::new(shift.x + i as f32 * 106.0, shift.y, 40.0, shift.h);
            if button(c, cx, ("assist shift", i), r, "", Look::Plain) {
                self.nudge_sections(cx, by);
            }
            point(c, r.center(), by as f32, 14.0, look::CREAM);
        }
        c.text(
            &mut cx.fonts,
            Face::Regular,
            "Bar",
            vec2(shift.center().x, shift.y + 30.0),
            19.0,
            Align::Center,
            look::DUST,
        );
        self.explain(cx, shift, "Move sections");
        match clicked {
            Some("as is") => {
                if let Some(a) = &mut self.assist {
                    a.arm(None);
                }
            }
            Some("more") => {
                if let Some(a) = &mut self.assist {
                    a.more ^= true;
                }
            }
            Some("all") => self.toggle_all(cx),
            Some("fill") => self.fill_difficulty(cx),
            _ => {}
        }
    }

    fn explain(&mut self, cx: &Cx, r: Rect, words: &str) {
        if cx.desk.over(r)
            && cx.desk.still > 0.35
            && let Some(a) = &mut self.assist
        {
            // Above the row, as there is nothing but the edge of the window below.
            let left = Rect::new((r.x - 12.0).min(1530.0), r.y - 62.0, 0.0, r.h);
            a.tip = Some((left, words.into()));
        }
    }

    /// The sample of a side.
    fn draw_sample(&mut self, cx: &mut Cx, c: &mut Canvas, side: usize, r: Rect) {
        let Some(a) = &self.assist else { return };
        let Some(board) = a.board() else { return };
        let count = board.samples()[side];
        let color = [theme::GREEN, theme::BLUE][side];
        let used = a.armed.is_some_and(|m| board.make(a.here, m, a.taste).samples[side]);
        let flash = (1.0 - a.changed[side] / 0.4).max(0.0);
        let song = ["A", "B"][board.song(side).min(1)];
        let strength = if used { 1.0 } else { 0.45 };
        let edge = if used { color } else { look::LINE };
        c.rect(r, 3.0, Paint::from(look::WELL).stroke(1.5 + flash, edge).glow(14.0 * flash, color.fade(flash)));
        let mut turn = 0;
        for (i, (x, by)) in [(r.x + 4.0, -1), (r.right() - 42.0, 1)].into_iter().enumerate() {
            let b = Rect::new(x, r.y + 4.0, 38.0, r.h - 8.0);
            if button(c, cx, ("sample", side, i), b, "", if count > 1 { Look::Plain } else { Look::Off }) {
                turn = by;
            }
            point(c, b.center(), by as f32, 13.0, look::CREAM);
        }
        let inner = Rect::new(r.x + 50.0, r.y, r.w - 100.0, r.h);
        let t = cx.desk.touch(Id::new(("sample wave", side)), inner);
        if t.hover {
            cx.desk.cursor = Cursor::Hand;
        }
        let wave = Rect::new(inner.x + 30.0, r.y + 7.0, inner.w - 72.0, r.h - 14.0);
        if let Some((sound, from, to)) = self.sample_at(side)
            && let Some(m) = self.sound.as_ref().and_then(|s| s.materials.get(sound))
        {
            let n = (wave.w / 3.0) as usize;
            let part = |i: usize| from + (to - from) * i as f64 / n as f64;
            let peaks: Vec<f32> = (0..n)
                .map(|i| {
                    let (lo, hi) = m.wave.range(part(i), part(i + 1));
                    hi.max(-lo)
                })
                .collect();
            let top = peaks.iter().copied().fold(0.05, f32::max);
            for (i, p) in peaks.iter().enumerate() {
                let h = (p / top * wave.h).max(2.0);
                let y = wave.center().y - h / 2.0;
                let bright = lerp(strength, 1.0, flash);
                c.rect(
                    Rect::new(wave.x + i as f32 * 3.0, y, 2.0, h),
                    1.0,
                    color.mix(Color::WHITE, 0.6 * flash).fade(bright),
                );
            }
        }
        let color = if used { look::CREAM } else { look::DUST };
        c.text(
            &mut cx.fonts,
            Face::Poster,
            song,
            vec2(inner.x + 10.0, r.center().y + 10.0),
            27.0,
            Align::Center,
            color,
        );
        key(c, cx, vec2(inner.right() - 28.0, r.center().y - 1.0), ["Q", "W"][side], 15.0, None);
        if t.clicked {
            self.play_sample(cx, side);
        } else if turn != 0 {
            self.change_sample(cx, side, turn);
        }
    }

    /// The name of a placed move flies from its card to its section.
    fn draw_stamp(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(a) = &self.assist else { return };
        let Some(s) = &a.stamp else { return };
        let card = place(s.slot);
        // The card lights up and lets go.
        let lit = (1.0 - s.age / 0.28).max(0.0);
        if lit > 0.0 {
            c.rect(
                card.grow(14.0 * (1.0 - lit)),
                6.0,
                Paint::from(Color::WHITE.fade(0.5 * lit)).stroke(3.0, look::PINK.fade(lit)),
            );
        }
        if s.age >= FLIGHT {
            return;
        }
        let (from, to) = (card.center(), cell(s.spot, a.count.len()).center());
        let k = Ease::InOutCubic.at(s.age / FLIGHT);
        let at = vec2(lerp(from.x, to.x, k), lerp(from.y, to.y, k * k));
        let name = s.what.name().to_uppercase();
        let size = lerp(34.0, 22.0, k);
        let w = cx.fonts.width(Face::Poster, &name, size) + 28.0;
        c.scope(|c| {
            c.rotate_at(at, -0.05 * (1.0 - k));
            let r = Rect::centered(at, w, size * 1.5);
            c.rect(r, 4.0, Paint::horizontal(look::PINK, look::PLUM).shadow(0.0, 8.0, 20.0, rgba(0, 0.7)));
            c.text(&mut cx.fonts, Face::Poster, &name, at + vec2(0.0, size * 0.36), size, Align::Center, Color::WHITE);
        });
    }
}
