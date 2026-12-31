//! Results after a song: facts, score, stars and the high score, shown one after another.

use super::{Mode, Play, pop};
use crate::app::{Cx, Go, Nav, Screen};
use crate::highway::effects::Dice;
use crate::look::{self, Hang};
use crate::sfx::ROLL;
use crate::street::Spot;
use crate::theme;
use djc_core::{Difficulty, Power, Replay, Stats};
use djc_song::{Placement, ScoreEntry, Song};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};

pub struct Results {
    song: Song,
    difficulty: Difficulty,
    chart: u64,
    stats: Stats,
    mode: Mode,
    replay: Option<Replay>,
    power: Option<Power>,
    placement: Option<Placement>,
    problem: Option<String>,
    saved: bool,
    t: Timeline,
    /// Cues up to this time have been played.
    heard: f32,
    spin: f32,
}

// Seconds. The times after STARS depend on the number of stars.
const FACTS: f32 = 0.55;
const FACT_STEP: f32 = 0.12;
const COUNT: f32 = 1.40;
const SLAM: f32 = COUNT + ROLL;
const STARS: f32 = SLAM + 0.55;
const STAR_STEP: f32 = 0.38;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cue {
    Fact(usize),
    Roll,
    Slam,
    Star(u32),
    Finale,
}

fn finale(stars: u32) -> f32 {
    STARS + STAR_STEP * stars as f32 + 0.30
}

fn cues(facts: usize, stars: u32) -> Vec<(f32, Cue)> {
    let facts = (0..facts).map(|i| (FACTS + FACT_STEP * i as f32, Cue::Fact(i)));
    let stars_in = (0..stars).map(|i| (STARS + STAR_STEP * i as f32, Cue::Star(i)));
    facts.chain([(COUNT, Cue::Roll), (SLAM, Cue::Slam)]).chain(stars_in).chain([(finale(stars), Cue::Finale)]).collect()
}

impl Results {
    pub fn new(song: Song, difficulty: Difficulty, chart: u64, stats: Stats, mode: Mode) -> Self {
        Self {
            song,
            difficulty,
            chart,
            stats,
            mode,
            replay: None,
            power: None,
            placement: None,
            problem: None,
            saved: false,
            t: Timeline::default(),
            heard: 0.0,
            spin: 0.0,
        }
    }

    pub fn with_replay(mut self, replay: Replay) -> Self {
        self.replay = Some(replay);
        self
    }

    pub fn powered(mut self, power: Option<Power>) -> Self {
        self.power = power;
        self
    }

    /// For captures: as if the score had been saved.
    pub fn placed(mut self, placement: Placement) -> Self {
        (self.placement, self.saved) = (Some(placement), true);
        self
    }

    fn finale(&self) -> f32 {
        finale(self.stats.stars)
    }

    fn good(&self) -> bool {
        self.stats.stars >= 3
    }

    fn play_cue(&self, cx: &mut Cx, cue: Cue) {
        let (clip, gain, speed) = match cue {
            Cue::Fact(i) => (&cx.sfx.tick, 0.8, 1.0 + 0.05 * i as f32),
            Cue::Roll => (&cx.sfx.roll, 0.9, 1.0),
            Cue::Slam => (&cx.sfx.slam, 0.9, 1.0),
            // First five notes of a major scale.
            Cue::Star(i) => (&cx.sfx.star, 1.0, [1.0, 1.122, 1.26, 1.335, 1.498][i.min(4) as usize]),
            Cue::Finale if self.good() => (&cx.sfx.fanfare, 1.0, 1.0),
            Cue::Finale => (&cx.sfx.finish, 1.0, 1.0),
        };
        cx.audio.sfx(clip, gain, 0.0, speed);
    }

    pub fn save(&mut self, cx: &mut Cx) {
        self.saved = true;
        if self.mode != Mode::Player || cx.offline {
            return;
        }
        let entry = ScoreEntry { power: self.power, ..ScoreEntry::new(&cx.settings.player, &self.stats) };
        match cx.scores.add(&self.song.id, self.difficulty, self.chart, entry, self.replay.as_ref()) {
            Ok(p) => {
                self.placement = Some(p);
                if p.replay_lost {
                    self.problem = Some("The score is saved, but its replay could not be.".into());
                }
            }
            Err(e) => {
                log::error!("score could not be saved: {e}");
                self.problem = Some(format!("Score could not be saved: {e}"));
            }
        }
    }
}

impl Screen for Results {
    fn song(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        if !self.saved {
            self.save(cx);
        }
        self.t.tick(dt);
        for (_, cue) in cues(FACT_COUNT, self.stats.stars).into_iter().filter(|c| c.0 > self.heard && c.0 <= self.t.t) {
            self.play_cue(cx, cue);
        }
        self.heard = self.t.t;
        // The record speeds up during the drum roll and slows down after the last star.
        let rush = self.t.ease(COUNT, ROLL, Ease::InQuad) * (1.0 - self.t.ease(self.finale(), 1.5, Ease::OutCubic));
        self.spin += dt * (3.49 + 9.0 * rush);
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match nav {
            // The first press skips to the finale, so nobody leaves by accident.
            Nav::Confirm | Nav::Back | Nav::Start if self.t.t < self.finale() => {
                self.heard = self.finale() - 1e-3;
                self.t.t = self.heard;
                Go::Stay
            }
            Nav::Confirm | Nav::Back => pop(cx),
            Nav::Alt => match Play::new(cx, &self.song, self.difficulty, self.mode) {
                Ok(p) => {
                    cx.play_sfx(|s| &s.confirm);
                    Go::Replace(Box::new(p.powered(self.power)))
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
        let (end, good) = (self.finale(), self.good());
        let hits = std::iter::once((SLAM, 9.0))
            .chain((0..self.stats.stars).map(|i| (STARS + STAR_STEP * i as f32, 5.0 + 2.0 * i as f32)))
            .chain(good.then_some((end + CHEER, 16.0)));
        // Screen shake and lamp flash on every hit.
        let (mut kick, mut flare) = (0.0, 0.0f32);
        for (from, size) in hits.filter(|h| t.t >= h.0) {
            let since = t.t - from;
            kick += size * (-since * 11.0).exp() * (since * 62.0).cos();
            flare = flare.max((-since * 5.0).exp());
        }
        cx.street.jolt(flare);
        // Dim the street during the drum roll.
        let hush = t.ease(COUNT, ROLL, Ease::InOutCubic) * (1.0 - t.ease(SLAM, 0.12, Ease::OutCubic));

        c.scope(|c| {
            c.translate(kick * 0.35, kick);
            let title = if self.mode == Mode::Demo { "DEMO COMPLETE" } else { "SET COMPLETE" };
            look::board(cx, c, Spot::Results, (X, W), title, 0.13, &t, |cx, c| {
                self.draw_song(cx, c);
                self.draw_score(cx, c);
                self.draw_facts(cx, c);
                self.draw_stars(c);
            });
            self.draw_sleeve(cx, c);
            self.draw_board(cx, c);
        });
        if let Some(s) = &mut c.stage {
            s.light *= 1.0 - 0.55 * hush + 0.35 * flare;
        }
        if good {
            self.draw_confetti(c, end + CHEER);
        }
        let last = if t.t < end { ("SKIP", theme::GREEN, "Enter") } else { ("CONTINUE", theme::GREEN, "Enter") };
        look::hints(cx, c, &[last, ("PLAY AGAIN", theme::BLUE, look::BLUE_KEY)]);
    }
}

const FACT_COUNT: usize = 6;
/// Left edge and width of the board.
const X: f32 = 130.0;
const W: f32 = 900.0;
const STAR_Y: f32 = 478.0;
const STAR_SIZE: f32 = 60.0;
/// The loudest moment of the fanfare, seconds after its start.
const CHEER: f32 = 0.64;

fn star_at(i: usize) -> Vec2 {
    vec2(X + 130.0 + 160.0 * i as f32, STAR_Y)
}

impl Results {
    fn draw_song(&self, cx: &mut Cx, c: &mut Canvas) {
        let tw = cx.fonts.width(Face::Bold, self.difficulty.name(), 28.0) + 22.0;
        let room = W - 110.0 - tw;
        let (title, size) = theme::shrink(&mut cx.fonts, Face::Bold, &self.song.file.title(), 44.0, 28.0, room);
        theme::label(c, &mut cx.fonts, &title, vec2(X + 40.0, 334.0), size, Align::Left, Color::WHITE);
        let (artist, size) = theme::shrink(&mut cx.fonts, Face::Regular, &self.song.file.artist(), 28.0, 22.0, room);
        c.text(&mut cx.fonts, Face::Regular, &artist, vec2(X + 40.0, 372.0), size, Align::Left, theme::MUTED);
        theme::tag(c, &mut cx.fonts, self.difficulty.name(), vec2(X + W - 40.0 - tw, 304.0), 28.0);
    }

    /// Shown until the high scores take its place.
    fn draw_sleeve(&self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let enter = t.ease(0.12, 0.7, Ease::OutQuint) * (1.0 - t.ease(self.finale(), 0.35, Ease::InCubic));
        if enter <= 0.0 {
            return;
        }
        let roll = t.ease(COUNT, ROLL, Ease::InOutCubic);
        let r = Rect::centered(vec2(1390.0, 590.0), 520.0, 520.0);
        look::hang(cx, c, r.center(), Hang { near: 90.0 * roll, ..Hang::new(-0.18, enter) }, |_, c| {
            c.rotate_at(r.center(), 0.03);
            let out = 0.35 + 0.65 * t.ease(0.5, 0.8, Ease::OutQuint);
            look::sleeve(c, r, Some(&self.song.id), out, self.spin, theme::difficulty(self.difficulty));
        });
    }

    /// Revealed by a brush that follows the count.
    fn draw_score(&self, cx: &mut Cx, c: &mut Canvas) {
        let (t, s) = (self.t, &self.stats);
        let count = t.ease(COUNT, ROLL, Ease::InOutCubic);
        let hit = t.pulse(SLAM, 0.5);
        let r = Rect::new(X + 10.0, 556.0, W - 20.0, 158.0);
        look::stroke(c, r.shift(8.0, 11.0), 6.0, count, rgba(0, 0.6), rgba(0, 0.6));
        look::stroke(
            c,
            r,
            6.0,
            count,
            look::PINK.mix(Color::WHITE, 0.6 * hit),
            look::PLUM.mix(Color::WHITE, 0.35 * hit),
        );
        if t.t >= COUNT {
            let shown = theme::thousands((s.score as f64 * count as f64).round() as u32);
            let size = 132.0;
            // Laid out for the final number, so nothing moves while it counts.
            let whole = theme::thousands(s.score)
                .chars()
                .map(|ch| cx.fonts.width(Face::Poster, if ch == ',' { "," } else { "0" }, size))
                .sum::<f32>();
            let at = vec2(X + 60.0 + whole, r.center().y + size * 0.36);
            let middle = vec2(X + 60.0 + whole / 2.0, r.center().y);
            look::raised(c, middle, 34.0 + 150.0 * hit, |c| {
                look::tally(c, &mut cx.fonts, &shown, at, size, look::ACID.mix(Color::WHITE, hit))
            });
            look::splash(c, middle, vec2(whole, 90.0), t.t - SLAM, 41);
        }
        let record = self.placement.is_some_and(|p| p.is_record(s.score));
        let stamps: Vec<&str> =
            [("NEW RECORD", record), ("FULL COMBO", s.full_combo())].into_iter().filter(|x| x.1).map(|x| x.0).collect();
        for (i, text) in stamps.iter().enumerate() {
            let from = self.finale() + CHEER + 0.18 * i as f32;
            if t.t < from {
                continue;
            }
            let far = 1.0 - t.ease(from, 0.18, Ease::OutQuint);
            let at = vec2(X + W - 100.0, r.center().y + (i as f32 - (stamps.len() as f32 - 1.0) / 2.0) * 74.0);
            look::raised(c, at, 70.0 + 700.0 * far, |c| {
                c.fade(t.ease(from, 0.08, Ease::Linear)).rotate_at(at, -0.07 + 0.05 * i as f32);
                look::stamp(c, &mut cx.fonts, text, at, 40.0, 13.0 + 4.0 * i as f32);
            });
        }
    }

    fn draw_facts(&self, cx: &mut Cx, c: &mut Canvas) {
        let (t, s) = (self.t, &self.stats);
        let ms = s.mean_error * 1000.0;
        let timing = if s.notes_hit == 0 {
            "-".to_owned()
        } else if ms.abs() < 1.0 {
            "on the beat".into()
        } else {
            format!("{:.0} ms {}", ms.abs(), if ms > 0.0 { "late" } else { "early" })
        };
        let facts: [(&str, String); FACT_COUNT] = [
            ("Notes hit", format!("{} / {}", s.notes_hit, s.notes_total)),
            ("Crossfades", format!("{} / {}", s.fades_hit, s.fades_total)),
            ("Accuracy", format!("{:.1}%", s.percent())),
            ("Perfect timing", s.perfects.to_string()),
            ("Best streak", s.best_streak.to_string()),
            ("Average timing", timing),
        ];
        let cell = vec2((W - 90.0) / 3.0, 138.0);
        for (i, (name, value)) in facts.iter().enumerate() {
            let from = FACTS + FACT_STEP * i as f32;
            if t.t < from {
                continue;
            }
            let at = vec2(X + 55.0 + cell.x * (i % 3) as f32, 800.0 + cell.y * (i / 3) as f32);
            let far = 1.0 - t.ease(from, 0.22, Ease::OutQuint);
            look::raised(c, at + vec2(cell.x / 2.0, -20.0), 420.0 * far, |c| {
                c.fade(t.ease(from, 0.10, Ease::Linear));
                let (value, size) = theme::shrink(&mut cx.fonts, Face::Poster, value, 62.0, 36.0, cell.x - 34.0);
                look::letters(c, &mut cx.fonts, &value, at, size, Align::Left, look::PAPER.mix(Color::WHITE, far));
                c.text(&mut cx.fonts, Face::Regular, name, at + vec2(2.0, 40.0), 28.0, Align::Left, rgb(0xb4a9b2));
            });
        }
    }

    fn draw_stars(&self, c: &mut Canvas) {
        let t = self.t;
        let enter = t.ease(0.2, 0.4, Ease::OutQuint);
        for i in 0..5 {
            c.star(star_at(i), STAR_SIZE, Paint::from(rgba(0, 0.35 * enter)).stroke(3.0, rgba(0xffffff, 0.20 * enter)));
        }
        for i in 0..self.stats.stars as usize {
            let (at, land) = (star_at(i), STARS + STAR_STEP * i as f32);
            // Seconds in the air before it lands with the sound.
            const FLIGHT: f32 = 0.20;
            if t.t < land - FLIGHT {
                continue;
            }
            let far = 1.0 - Ease::InQuad.at((t.t - land + FLIGHT) / FLIGHT);
            let since = (t.t - land).max(0.0);
            // In the finale they all jump once more, left to right.
            let wave = t.pulse(self.finale() + CHEER + 0.05 * i as f32, 0.7) * self.good() as u8 as f32;
            let flash = if t.t >= land { t.pulse(land, 0.30) } else { 0.0 };
            let lean = [-0.10, 0.07, -0.04, 0.12, -0.08][i];
            look::raised(c, at, 26.0 + 1500.0 * far + 320.0 * wave, |c| {
                c.fade((1.0 - far * 0.7).min(1.0)).rotate_at(at, lean + 1.1 * far + 0.25 * wave);
                let squash = 1.0 - 0.18 * (since * 30.0).sin() * (-since * 13.0).exp();
                look::sticker(c, at, STAR_SIZE * squash, flash);
            });
            if t.t >= land {
                look::splash(c, at, vec2(90.0, 90.0), since, i as u32 * 9 + 5);
            }
        }
    }

    /// The high scores with this run marked.
    fn draw_board(&self, cx: &mut Cx, c: &mut Canvas) {
        let from = self.finale() + 0.1;
        let since = Timeline { t: self.t.t - from };
        if since.t <= 0.0 {
            return;
        }
        let r = Rect::new(1130.0, 252.0, 660.0, 770.0);
        look::hang(cx, c, r.center(), Hang::new(-0.14, since.ease(0.0, 0.5, Ease::OutQuint)), |cx, c| {
            let orange = rgb(0xe07a10);
            look::slab(c, r, orange, 7.0);
            let board = cx.scores.board(&self.song.id, self.difficulty, self.chart).to_vec();
            let note = match (&self.problem, self.mode) {
                (Some(p), _) => p.as_str(),
                (_, Mode::Demo) => "Demo runs are not added to the board.",
                _ => "",
            };
            let lines = cx.fonts.wrap(Face::Regular, note, 26.0, r.w - 60.0);
            let low = r.bottom() - 18.0 - 34.0 * lines.len() as f32;
            super::scores::board(
                c,
                cx,
                &board,
                self.placement.and_then(|p| p.rank),
                None,
                Rect::new(r.x + 24.0, r.y + 66.0, r.w - 48.0, low - r.y - 66.0),
                &since,
            );
            for (i, line) in lines.iter().enumerate() {
                c.text(
                    &mut cx.fonts,
                    Face::Regular,
                    line,
                    vec2(r.x + 30.0, low + 28.0 + 34.0 * i as f32),
                    26.0,
                    Align::Left,
                    look::ACID,
                );
            }
            look::banner(
                c,
                &mut cx.fonts,
                "HIGH SCORES",
                vec2(r.x + 34.0, r.y + 30.0),
                since.ease(0.18, 0.32, Ease::OutCubic),
                orange,
            );
        });
    }

    /// From both lower corners. Five stars get the most.
    fn draw_confetti(&self, c: &mut Canvas, from: f32) {
        let t = self.t.t - from;
        if !(0.0..5.0).contains(&t) {
            return;
        }
        let colors = [look::ACID, look::PINK, rgb(0xf07a12), rgb(0x1fae9f), look::PAPER, Color::WHITE];
        let mut dice = Dice::new(77);
        for i in 0..90 * (self.stats.stars as usize - 2) {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let (across, up) = (dice.range(150.0, 1150.0), dice.range(900.0, 2100.0));
            let (flip, turn, size, late) =
                (dice.range(4.0, 11.0), dice.range(-4.0, 4.0), dice.range(12.0, 25.0), dice.range(0.0, 0.18));
            let sway = dice.range(0.0, 6.0);
            let t = t - late;
            if t < 0.0 {
                continue;
            }
            // Air stops paper almost at once, then it drifts down.
            let slow = (1.0 - (-2.6 * t).exp()) / 2.6;
            let p = vec2(
                960.0 + side * 1000.0 - side * across * slow * 2.0 + 26.0 * (t * 2.6 + sway).sin(),
                1220.0 - up * slow * 1.35 + 95.0 * t * t,
            );
            let color = colors[i % colors.len()];
            c.scope(|c| {
                c.fade((5.0 - t).clamp(0.0, 1.0)).rotate_at(p, turn * t + sway);
                let face = (flip * t + sway).cos();
                c.rect(
                    Rect::centered(p, size, size * 0.62 * face.abs().max(0.08)),
                    0.0,
                    color.scale(0.65 + 0.35 * face),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_happens_in_order() {
        for stars in 0..=5 {
            let all = cues(FACT_COUNT, stars);
            assert!(all.windows(2).all(|w| w[0].0 < w[1].0), "{stars} stars: {all:?}");
            assert_eq!(all.iter().filter(|c| matches!(c.1, Cue::Star(_))).count(), stars as usize);
            assert_eq!(all.last(), Some(&(finale(stars), Cue::Finale)));
            assert!(finale(stars) < 6.0, "nobody waits longer than this");
        }
    }
}
