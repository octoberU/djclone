//! Results of a battle: both players side by side, and what decided it.

use super::duel::{Duel, Setup};
use super::pop;
use crate::app::{Cx, Go, Nav, Screen};
use crate::highway::palette::TEAMS;
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::Battle;
use djc_core::battle::Mode;
use djc_song::Song;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};

/// The boards of both players.
const BOARDS: [Rect; 2] = [Rect::new(120.0, 322.0, 700.0, 694.0), Rect::new(1100.0, 322.0, 700.0, 694.0)];

// Seconds.
const FACTS: f32 = 0.5;
const FACT_STEP: f32 = 0.10;
/// The strip of checkpoints fills up one by one.
const STRIP: f32 = 1.1;
const STRIP_TIME: f32 = 1.2;
const VERDICT: f32 = 2.6;

pub struct DuelResults {
    song: Song,
    setup: Setup,
    battle: Battle,
    problem: Option<String>,
    t: Timeline,
    heard: f32,
}

impl DuelResults {
    pub fn new(song: Song, setup: Setup, battle: Battle) -> Self {
        Self { song, setup, battle, problem: None, t: Timeline::default(), heard: 0.0 }
    }

    fn winner(&self) -> Option<usize> {
        self.battle.winner().flatten()
    }

    /// Whether somebody at this computer has a reason to celebrate.
    fn good(&self) -> bool {
        self.winner().is_none_or(|w| self.setup.players[w].control.human())
    }

    /// When each checkpoint appears on the strip.
    fn cell(&self, i: usize) -> f32 {
        STRIP + STRIP_TIME * i as f32 / self.battle.results().len().max(1) as f32
    }

    /// The number that decided the battle, and what it counts.
    fn figure(&self, who: usize) -> (String, &'static str) {
        let s = &self.battle.sides[who];
        match self.battle.mode {
            Mode::Checkpoint | Mode::DjBattle => (self.battle.wins(who).to_string(), "Checkpoints won"),
            Mode::Stars | Mode::PowerDecks => (theme::thousands(s.score()), "Score"),
            Mode::Streak => (self.battle.banked(who).to_string(), "Best banked streak"),
            Mode::Accumulator => (self.battle.banked(who).to_string(), "Banked in total"),
        }
    }

    fn facts(&self, who: usize) -> Vec<(&'static str, String)> {
        let stats = self.battle.sides[who].stats();
        let mut facts = vec![
            ("Accuracy", format!("{:.1}%", stats.percent())),
            ("Notes hit", format!("{} / {}", stats.notes_hit, stats.notes_total)),
            ("Longest streak", stats.best_streak.to_string()),
            ("Perfect timing", stats.perfects.to_string()),
            ("Crossfades", format!("{} / {}", stats.fades_hit, stats.fades_total)),
        ];
        facts.push(match self.battle.mode {
            Mode::Stars | Mode::PowerDecks => ("Rewinds used", self.battle.rewinds_used(who).to_string()),
            _ => ("Score", theme::thousands(stats.score)),
        });
        facts
    }

    fn draw_player(&self, cx: &mut Cx, c: &mut Canvas, who: usize) {
        let (t, r, p) = (self.t, BOARDS[who], &self.setup.players[who]);
        let team = TEAMS[who];
        look::slab(c, r, team, 3.0 + 4.0 * who as f32);
        let x = r.x + 40.0;
        // What decided it.
        let (figure, what) = self.figure(who);
        let k = t.ease(FACTS, 0.25, Ease::OutQuint);
        let band = Rect::new(r.x + 12.0, r.y + 118.0, r.w - 24.0, 150.0);
        look::stroke(c, band, 6.0 + who as f32, k, team, team.scale(0.45));
        let win = self.winner() == Some(who);
        let hit = if win { t.pulse(VERDICT, 0.5) } else { 0.0 };
        look::raised(c, band.center(), 30.0 + 140.0 * hit, |c| {
            c.fade(k);
            let (figure, size) = theme::shrink(&mut cx.fonts, Face::Poster, &figure, 128.0, 60.0, 400.0);
            let at = vec2(x + 6.0, band.center().y + size * 0.36);
            look::letters(c, &mut cx.fonts, &figure, at, size, Align::Left, Color::WHITE);
            let at = vec2(r.right() - 40.0, band.center().y + 11.0);
            c.text(&mut cx.fonts, Face::Bold, what, at, 32.0, Align::Right, rgba(0xffffff, 0.92));
        });
        let stars = self.battle.sides[who].stats().stars;
        for i in 0..5 {
            let at = vec2(x + 24.0 + 58.0 * i as f32, r.y + 318.0);
            let k = t.ease(FACTS + 0.1 * i as f32, 0.25, Ease::OutBack);
            if i < stars as usize {
                look::raised(c, at, 160.0 * (1.0 - k), |c| {
                    c.fade(k);
                    look::sticker(c, at, 23.0, 0.0);
                });
            } else {
                c.star(at, 23.0, Paint::from(rgba(0, 0.35)).stroke(2.0, rgba(0xffffff, 0.22)));
            }
        }
        let tw = cx.fonts.width(Face::Bold, p.difficulty.name(), 26.0) + 22.0;
        theme::tag(c, &mut cx.fonts, p.difficulty.name(), vec2(r.right() - 40.0 - tw, r.y + 302.0), 26.0);
        let cell = vec2((r.w - 80.0) / 2.0, 104.0);
        for (i, (name, value)) in self.facts(who).into_iter().enumerate() {
            let from = FACTS + 0.2 + FACT_STEP * i as f32;
            let far = 1.0 - t.ease(from, 0.22, Ease::OutQuint);
            if t.t < from {
                continue;
            }
            let at = vec2(x + cell.x * (i % 2) as f32, r.y + 420.0 + cell.y * (i / 2) as f32);
            look::raised(c, at + vec2(cell.x / 2.0, -14.0), 380.0 * far, |c| {
                c.fade(1.0 - far);
                let (value, size) = theme::shrink(&mut cx.fonts, Face::Poster, &value, 50.0, 30.0, cell.x - 24.0);
                look::letters(c, &mut cx.fonts, &value, at, size, Align::Left, look::PAPER);
                c.text(&mut cx.fonts, Face::Regular, name, at + vec2(1.0, 33.0), 24.0, Align::Left, rgb(0xb4a9b2));
            });
        }
        let (name, _) = theme::shrink(&mut cx.fonts, Face::Poster, &p.name, 88.0, 87.0, r.w - 190.0);
        look::banner(c, &mut cx.fonts, &name, vec2(r.x + 34.0, r.y + 44.0), t.ease(0.18, 0.32, Ease::OutCubic), team);
        self.draw_verdict(cx, c, who, vec2(r.right() - 105.0, r.y + 34.0));
    }

    fn draw_verdict(&self, cx: &mut Cx, c: &mut Canvas, who: usize, at: Vec2) {
        if self.t.t < VERDICT {
            return;
        }
        let win = self.winner() == Some(who);
        let text = match self.winner() {
            None => "DRAW",
            Some(_) if win => "WINNER!",
            _ => "LOSER",
        };
        let far = 1.0 - self.t.ease(VERDICT, 0.18, Ease::OutQuint);
        look::raised(c, at, 90.0 + 700.0 * far, |c| {
            c.fade(1.0 - far).rotate_at(at, if win { -0.09 } else { 0.05 });
            if win || self.winner().is_none() {
                look::stamp(c, &mut cx.fonts, text, at, 54.0, 13.0);
            } else {
                let w = cx.fonts.width(Face::Poster, text, 44.0);
                look::stroke(c, Rect::centered(at, w + 110.0, 72.0), 9.0, 1.0, rgb(0x39323b), rgb(0x241e26));
                c.text(&mut cx.fonts, Face::Poster, text, at + vec2(0.0, 16.0), 44.0, Align::Center, rgb(0xb4a9b2));
            }
        });
        if win {
            look::splash(c, at, vec2(240.0, 90.0), self.t.t - VERDICT, 31);
        }
    }

    /// Who won each checkpoint, in their order, between the boards. The upper half belongs to the first player.
    fn draw_strip(&self, c: &mut Canvas) {
        let all = self.battle.marks().len();
        if all == 0 {
            return;
        }
        let r = Rect::new(876.0, 390.0, 168.0, 580.0);
        let pitch = (r.h / all as f32).min(74.0);
        let top = r.y + (r.h - pitch * all as f32) / 2.0;
        for i in 0..all {
            let y = top + pitch * i as f32;
            for (who, color) in TEAMS.into_iter().enumerate() {
                let cell = Rect::new(r.x + 87.0 * who as f32, y, 81.0, pitch - 7.0);
                c.rect(cell, 2.0, Paint::from(rgba(0x0b080c, 0.85)).stroke(2.0, rgb(0x3b303c)));
                let won = self.battle.results().get(i).copied().flatten() == Some(who);
                let k = self.t.ease(self.cell(i), 0.16, Ease::OutBack);
                if won && self.t.t > self.cell(i) {
                    let paint = Paint::vertical(color.mix(Color::WHITE, 0.35), color).glow(12.0, color.fade(0.5));
                    look::raised(c, cell.center(), 220.0 * (1.0 - k), |c| c.rect(cell.grow(-3.0), 2.0, paint));
                }
            }
        }
    }
}

impl Screen for DuelResults {
    fn song(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        let new = self.heard..self.t.t;
        let landed = (0..self.battle.results().len()).filter(|&i| new.contains(&self.cell(i))).count();
        if landed > 0 {
            cx.play_sfx(|s| &s.tick);
        }
        if new.contains(&VERDICT) {
            cx.play_sfx(|s| &s.slam);
        }
        if new.contains(&(VERDICT + 0.2)) {
            let good = self.good();
            cx.play_sfx(move |s| if good { &s.fanfare } else { &s.finish });
        }
        self.heard = self.t.t;
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match nav {
            Nav::Confirm | Nav::Back | Nav::Start if self.t.t < VERDICT => {
                (self.heard, self.t.t) = (VERDICT - 1e-3, VERDICT - 1e-3);
                Go::Stay
            }
            Nav::Confirm | Nav::Back => pop(cx),
            Nav::Alt => match Duel::new(cx, &self.song, self.setup.clone()) {
                Ok(d) => {
                    cx.play_sfx(|s| &s.confirm);
                    Go::Replace(Box::new(d))
                }
                Err(e) => {
                    self.problem = Some(e.to_string());
                    Go::Stay
                }
            },
            _ => Go::Stay,
        }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::street(cx, c, Spot::Results);
        for (who, board) in BOARDS.iter().enumerate() {
            let yaw = if who == 0 { 0.13 } else { -0.13 };
            let enter = t.ease(0.08 * who as f32, 0.55, Ease::OutQuint);
            look::hang(cx, c, board.center(), Hang::new(yaw, enter), |cx, c| self.draw_player(cx, c, who));
        }
        c.scope(|c| {
            c.fade(t.ease(0.35, 0.3, Ease::OutQuint));
            self.draw_strip(c);
        });
        // The mix.
        let k = t.ease(0.1, 0.4, Ease::OutQuint);
        c.scope(|c| {
            c.fade(k).translate(0.0, -30.0 * (1.0 - k));
            let (title, size) = theme::shrink(&mut cx.fonts, Face::Bold, &self.song.file.title(), 46.0, 30.0, 1100.0);
            let mode = super::mode_name(self.setup.mode);
            let w = cx.fonts.width(Face::Bold, &title, size).max(cx.fonts.width(Face::Regular, mode, 28.0));
            let r = Rect::centered(vec2(960.0, 182.0), w + 240.0, 142.0);
            look::stroke(c, r, 21.0, 1.0, look::INK.fade(0.94), look::INK.fade(0.86));
            theme::label(c, &mut cx.fonts, &title, vec2(960.0, 180.0), size, Align::Center, Color::WHITE);
            let text = self.problem.as_deref().unwrap_or(mode);
            c.text(&mut cx.fonts, Face::Regular, text, vec2(960.0, 220.0), 28.0, Align::Center, look::ACID);
        });
        let first = if t.t < VERDICT { "SKIP" } else { "CONTINUE" };
        let again = if self.setup.players.iter().all(|p| p.control.human()) { "REMATCH" } else { "TRY AGAIN" };
        look::hints(cx, c, &[(first, theme::GREEN, "Enter"), (again, theme::BLUE, look::BLUE_KEY)]);
    }
}
