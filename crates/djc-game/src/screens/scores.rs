use super::decks::{power_color, power_name};
use super::{List, Play};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::street::Spot;
use crate::theme;
use djc_core::Difficulty;
use djc_song::{ScoreEntry, Song};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, rgb, vec2};

pub struct Scores {
    song: Song,
    difficulty: Difficulty,
    chart: u64,
    list: List,
    message: Option<String>,
    clicked: bool,
    t: Timeline,
}

impl Scores {
    pub fn new(song: Song, difficulty: Difficulty, chart: u64) -> Self {
        Self { song, difficulty, chart, list: List::new(0), message: None, clicked: false, t: Timeline::default() }
    }

    fn picked(&self, cx: &Cx) -> Option<ScoreEntry> {
        cx.scores.board(&self.song.id, self.difficulty, self.chart).get(self.list.index).cloned()
    }

    fn watch(&mut self, cx: &mut Cx) -> Go {
        let Some(entry) = self.picked(cx) else { return Go::Stay };
        if entry.replay.is_none() {
            self.message = Some("This run has no replay.".into());
            return Go::Stay;
        }
        let play = match cx.scores.replay(&entry) {
            Some(replay) => Play::watch(cx, &self.song, self.difficulty, &entry, replay).map_err(|e| e.to_string()),
            None => Err("The file of this replay is missing or damaged.".into()),
        };
        match play {
            Ok(play) => {
                cx.play_sfx(|s| &s.confirm);
                self.message = None;
                Go::Push(Box::new(play))
            }
            Err(e) => {
                self.message = Some(e);
                Go::Stay
            }
        }
    }
}

fn pitch(r: Rect) -> f32 {
    (r.h / 10.0).min(76.0)
}

/// Draws up to ten entries, highlighting `mine`. With a list, one can be picked to watch its replay.
pub fn board(
    c: &mut Canvas,
    cx: &mut Cx,
    entries: &[ScoreEntry],
    mine: Option<usize>,
    list: Option<&List>,
    r: Rect,
    t: &Timeline,
) {
    let pitch = pitch(r);
    let mine = mine.or(list.map(|l| l.index).filter(|&i| i < entries.len()));
    // A mark is painted once the row is there, and again wherever the list moves.
    let since = (t.t - 0.55).max(0.0).min(list.map_or(f32::MAX, |l| l.since));
    for i in 0..10 {
        let k = t.stagger(i, 0.3, 0.045, 0.4, Ease::OutQuint);
        let y = r.y + i as f32 * pitch;
        c.scope(|c| {
            c.fade(k).translate(60.0 * (1.0 - k), 0.0);
            let row = Rect::new(r.x, y, r.w, pitch - 6.0);
            if mine == Some(i) {
                look::mark(c, row, 4.0, since);
            } else {
                c.rect(row, 0.0, Paint::horizontal(rgb(0x2a212c), rgb(0x140f15)));
            }
            let base = y + pitch * 0.5 + 8.0;
            c.text(
                &mut cx.fonts,
                Face::Bold,
                &(i + 1).to_string(),
                vec2(row.x + 44.0, base),
                30.0,
                Align::Right,
                if mine == Some(i) { Color::WHITE } else { rgb(0x7a7a7a) },
            );
            let Some(e) = entries.get(i) else { return };
            let name = cx.fonts.fit(Face::Bold, &e.player, 30.0, r.w * 0.29);
            let up = if e.power.is_some() { 9.0 } else { 0.0 };
            c.text(&mut cx.fonts, Face::Bold, &name, vec2(row.x + 64.0, base - up), 30.0, Align::Left, theme::TEXT);
            if let Some(power) = e.power {
                let color = if mine == Some(i) { Color::WHITE } else { power_color(power) };
                let at = vec2(row.x + 64.0, base + 13.0);
                c.text(&mut cx.fonts, Face::Bold, power_name(power), at, 18.0, Align::Left, color);
            }
            for s in 0..5 {
                let at = vec2(row.x + r.w * 0.41 + 25.0 * s as f32, base - 10.0);
                c.star(
                    at,
                    10.0,
                    if s < e.stars { theme::LIME.into() } else { Paint::none().stroke(1.4, rgb(0x5a5a5a)) },
                );
            }
            c.text(
                &mut cx.fonts,
                Face::Bold,
                &theme::thousands(e.score),
                vec2(row.right() - 18.0, base),
                32.0,
                Align::Right,
                Color::WHITE,
            );
            if list.is_some() && e.replay.is_some() {
                let color = if mine == Some(i) { Color::WHITE } else { theme::MUTED };
                let at = vec2(row.x + r.w * 0.62, base - 2.0);
                c.text(&mut cx.fonts, Face::Bold, "REPLAY", at, 20.0, Align::Left, color);
            }
            if e.full_combo {
                c.text(
                    &mut cx.fonts,
                    Face::Bold,
                    "FC",
                    vec2(row.x + r.w * 0.41 + 128.0, base),
                    22.0,
                    Align::Left,
                    theme::LIME,
                );
            }
        });
    }
}

impl Screen for Scores {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.list.nav(cx, nav) {
            self.message = None;
        }
        match nav {
            Nav::Back => super::pop(cx),
            Nav::Confirm | Nav::Start => self.watch(cx),
            _ => Go::Stay,
        }
    }
    fn resume(&mut self, _cx: &mut Cx) {
        self.t.restart();
    }
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.len = cx.scores.board(&self.song.id, self.difficulty, self.chart).len();
        self.list.tick(dt);
        if std::mem::take(&mut self.clicked) { self.watch(cx) } else { Go::Stay }
    }
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let (x, w) = (460.0, 1000.0);
        let t = self.t;
        look::board(cx, c, Spot::Scores, (x, w), "HIGH SCORES", 0.10, &t, |cx, c| {
            let title = cx.fonts.fit(Face::Bold, &self.song.file.title(), 36.0, w - 300.0);
            theme::label(c, &mut cx.fonts, &title, vec2(x + 40.0, 322.0), 36.0, Align::Left, Color::WHITE);
            let tw = cx.fonts.width(Face::Bold, self.difficulty.name(), 28.0) + 22.0;
            theme::tag(c, &mut cx.fonts, self.difficulty.name(), vec2(x + w - 40.0 - tw, 292.0), 28.0);
            let entries = cx.scores.board(&self.song.id, self.difficulty, self.chart).to_vec();
            let r = Rect::new(x + 30.0, 346.0, w - 60.0, 670.0);
            let before = self.list.index;
            let rows = Rect { h: pitch(r) * entries.len() as f32, ..r };
            self.clicked |= self.list.mouse(cx, rows, r.y, pitch(r));
            if self.list.index != before {
                self.message = None;
            }
            board(c, cx, &entries, None, Some(&self.list), r, &t);
            if entries.is_empty() {
                c.text(
                    &mut cx.fonts,
                    Face::Bold,
                    "Nobody has played this yet.",
                    vec2(960.0, 690.0),
                    40.0,
                    Align::Center,
                    theme::TEXT,
                );
            }
        });
        if let Some(message) = &self.message {
            let w = cx.fonts.width(Face::Bold, message, 28.0) + 80.0;
            let r = Rect::centered(vec2(960.0, 154.0), w, 60.0);
            look::stroke(c, r, 9.0, 1.0, look::INK.fade(0.94), look::INK.fade(0.90));
            c.text(&mut cx.fonts, Face::Bold, message, vec2(960.0, 164.0), 28.0, Align::Center, look::ACID);
        }
        let back = ("BACK", theme::RED, "Esc");
        if self.picked(cx).is_some_and(|e| e.replay.is_some()) {
            look::hints(cx, c, &[("WATCH", theme::GREEN, "Enter"), back]);
        } else {
            look::hints(cx, c, &[back]);
        }
    }
}
