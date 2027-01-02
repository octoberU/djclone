//! The play screen apart from the record: score, stars, messages, song tag.

use crate::theme;
use djc_core::{Event, Session};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{
    Align, Canvas, Color, Face, Fonts, Paint, Pattern, Rect, ShapeKind, Vec2, homography, icon, rgb, rgba, vec2,
};

/// Shorter streaks are not shown.
const SHOW_STREAK: u32 = 15;

struct Popup {
    text: String,
    euphoria: bool,
    t: Timeline,
}

pub struct SongTag {
    pub tracks: Vec<(String, String)>,
}

pub struct Hud {
    tag: SongTag,
    tag_time: Timeline,
    popup: Option<Popup>,
    shown: f32,
    /// Level of the meter, up to 6: the stars and the cell above them. It eases toward the progress and never quite
    /// arrives, so it cannot say which stars are lit.
    stars: f32,
    /// Stars that are earned.
    lit: usize,
    star_pop: Timeline,
    streak_in: f32,
    streak: u32,
    hit: f32,
    clock: f32,
    /// Shown as a mirror image, like the highway.
    pub flipped: bool,
}

/// Draws in a flat box whose corners are given in perspective.
pub fn panel(c: &mut Canvas, size: Vec2, corners: [Vec2; 4], draw: impl FnOnce(&mut Canvas)) {
    c.scope(|c| {
        c.transform(homography(Rect::new(0.0, 0.0, size.x, size.y), corners));
        draw(c);
    });
}

pub fn carbon(top: u32, bottom: u32) -> Paint {
    Paint::vertical(rgb(top), rgb(bottom)).pattern(Pattern::Carbon(8.0, 0.055))
}

impl Hud {
    pub fn new(tag: SongTag) -> Self {
        Self {
            tag,
            tag_time: Timeline::default(),
            popup: None,
            shown: 0.0,
            stars: 0.0,
            lit: 0,
            star_pop: Timeline { t: 9.0 },
            streak_in: 0.0,
            streak: 0,
            hit: 9.0,
            clock: 0.0,
            flipped: false,
        }
    }

    pub fn message(&mut self, text: impl Into<String>, euphoria: bool) {
        self.popup = Some(Popup { text: text.into(), euphoria, t: Timeline::default() });
    }

    pub fn event(&mut self, e: &Event) {
        match e {
            Event::NoteHit { .. } => self.hit = 0.0,
            Event::HotStart { .. } => self.message("HOT START!", false),
            Event::Mixed { points, .. } if *points > 0 => self.message(format!("+{points}"), false),
            Event::EuphoriaEarned { .. } => self.message("EUPHORIA READY", true),
            Event::EuphoriaStarted => self.message("EUPHORIA!", true),
            Event::StreakLost { streak } if *streak >= 25 => self.message("STREAK LOST", false),
            Event::RewindReady => self.message("REWIND READY", false),
            Event::Rewound { .. } => self.message("REWIND!", false),
            Event::Star { .. } => self.star_pop.restart(),
            _ => {}
        }
    }

    pub fn update(&mut self, dt: f32, s: &Session) {
        self.clock += dt;
        self.hit += dt;
        self.tag_time.tick(dt);
        self.star_pop.tick(dt);
        if let Some(p) = &mut self.popup {
            p.t.tick(dt);
            if p.t.t > 1.7 {
                self.popup = None;
            }
        }
        let toward = |v: &mut f32, target: f32, rate: f32| *v += (target - *v) * (1.0 - (-dt * rate).exp());
        toward(&mut self.shown, s.score() as f32, 16.0);
        if (s.score() as f32 - self.shown).abs() < 2.0 {
            self.shown = s.score() as f32;
        }
        toward(&mut self.stars, s.star_progress() + s.beyond_stars(), 5.0);
        self.lit = s.star_progress().floor() as usize;
        toward(&mut self.streak_in, (s.streak() >= SHOW_STREAK) as u8 as f32, 14.0);
        // Keep the last number while the box folds away.
        if s.streak() >= SHOW_STREAK {
            self.streak = s.streak();
        }
    }

    /// `credits` keeps the song's names up, for the pause.
    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, credits: bool) {
        c.scope(|c| {
            if self.flipped {
                c.mirror();
            }
            self.star_meter(c);
            self.streak_box(c, fonts);
            self.score_box(c, fonts);
            self.song_tag(c, fonts, credits);
            self.popup(c, fonts);
        });
    }

    fn score_box(&self, c: &mut Canvas, fonts: &mut Fonts) {
        // Left side of the slab, then its face.
        panel(
            c,
            vec2(16.0, 66.0),
            [vec2(400.7, 428.0), vec2(416.0, 428.7), vec2(421.0, 496.6), vec2(409.0, 496.0)],
            |c| c.rect(Rect::new(0.0, 0.0, 16.0, 66.0), 0.0, carbon(0x3a3a38, 0x222222)),
        );
        let size = vec2(240.0, 66.0);
        panel(c, size, [vec2(415.8, 428.7), vec2(650.0, 448.6), vec2(646.0, 503.0), vec2(421.0, 496.6)], |c| {
            c.rect(
                Rect::new(0.0, 0.0, size.x, size.y),
                0.0,
                Paint::horizontal(rgb(0x3a383a), rgb(0x1c1c1c)).pattern(Pattern::Carbon(7.0, 0.05)),
            );
            let flash = (-self.hit * 9.0).exp();
            let digits = theme::digits().glow(8.0, rgba(0x1f6cff, 0.25 + 0.5 * flash));
            c.text(
                fonts,
                Face::Digits,
                &(self.shown.round() as u32).to_string(),
                vec2(9.0, 57.0),
                46.0,
                Align::Left,
                digits,
            );
        });
    }

    fn streak_box(&self, c: &mut Canvas, fonts: &mut Fonts) {
        if self.streak_in < 0.01 {
            return;
        }
        let size = vec2(126.0, 50.0);
        c.scope(|c| {
            c.fade(self.streak_in);
            c.translate(0.0, -34.0 * (1.0 - self.streak_in));
            panel(c, size, [vec2(411.0, 514.0), vec2(536.0, 516.0), vec2(535.0, 566.0), vec2(412.0, 567.0)], |c| {
                c.rect(Rect::new(0.0, 0.0, size.x, size.y), 4.0, carbon(0x2a2a2c, 0x121213).stroke(1.4, rgb(0x4c4c4e)));
                c.text(
                    fonts,
                    Face::Digits,
                    &self.streak.to_string(),
                    vec2(size.x / 2.0, 40.0),
                    31.0,
                    Align::Center,
                    theme::digits(),
                );
            });
        });
    }

    /// Seven cells: blank, five stars, blank. A glass block rises from the bottom. The last cell is full at the score of
    /// a flawless run.
    fn star_meter(&self, c: &mut Canvas) {
        let front = [vec2(438.5, 588.0), vec2(519.0, 583.0), vec2(525.5, 970.0), vec2(479.0, 986.0)];
        let side = [vec2(414.0, 590.0), front[0], front[3], vec2(463.5, 977.0)];
        let size = vec2(100.0, 700.0);
        // Where the lines between cells cross the right edge in the reference, from the top.
        const LINES: [f32; 8] = [583.0, 651.0, 717.5, 777.5, 833.5, 885.5, 931.0, 970.0];
        let flat = homography(Rect::new(0.0, 0.0, size.x, size.y), front).inverse();
        let lines = LINES.map(|y| {
            let p = flat * front[1].lerp(front[2], (y - LINES[0]) / (LINES[7] - LINES[0])).extend(1.0);
            p.y / p.z
        });
        panel(c, vec2(30.0, 700.0), side, |c| {
            c.rect(Rect::new(0.0, 0.0, 30.0, 700.0), 0.0, carbon(0x1c1c1c, 0x080808));
            lines[1..7].iter().for_each(|&y| c.rect(Rect::new(0.0, y - 2.0, 30.0, 4.0), 0.0, rgb(0x050505)));
        });
        panel(c, size, front, |c| {
            c.rect(Rect::new(0.0, 0.0, size.x, size.y), 0.0, carbon(0x333333, 0x0a0a0a));
            for i in 0..7 {
                let (y, next) = (lines[i], lines[i + 1]);
                c.rect(Rect::new(0.0, y - 1.0, size.x, 5.0), 0.0, rgba(0x8a8a8a, 0.32 - 0.04 * i as f32));
                if (1..6).contains(&i) {
                    c.star(
                        vec2(50.0, (y + next) / 2.0 + 2.0),
                        31.0,
                        Paint::from(rgba(0, 0.12)).stroke(2.4, rgb(0x4e4e50)),
                    );
                }
            }
        });
        if self.stars <= 0.002 {
            return;
        }
        // The blank cell and the first star share the first star's worth of progress.
        let cells = if self.stars < 1.0 { self.stars * 2.0 } else { 1.0 + self.stars };
        let cells = cells.min(7.0);
        let below = (cells as usize).min(6);
        let y = lines[7 - below] + (lines[6 - below] - lines[7 - below]) * (cells - below as f32);
        let fill = (size.y - y).max(24.0);
        let edge = rgb(0x3a8cff);
        let y = size.y - fill;
        let rise = |q: [Vec2; 4], w: f32| {
            let m = homography(Rect::new(0.0, 0.0, w, 700.0), q);
            let at = |x: f32, y: f32| {
                let p = m * vec2(x, y).extend(1.0);
                p.truncate() / p.z
            };
            [at(0.0, y), at(w, y), at(w, 714.0), at(0.0, 714.0)]
        };
        // The block is a little wider than the column it stands in.
        let mut face = rise(front, size.x);
        face[1] += vec2(9.0, -1.0);
        face[2] += vec2(9.0, -3.0);
        let mut left = rise(side, 30.0);
        left[0].x -= 4.0;
        left[3].x -= 1.0;
        // Glass: its glow behind, the light inside, its edges in front.
        let clock = self.clock;
        let glass = |c: &mut Canvas, w: f32, deep: u32| {
            let all = Rect::new(0.0, 0.0, w, fill);
            c.rect(all, 0.0, Paint::from(rgba(deep, 0.30)).glow(18.0, rgba(0x1f5cff, 0.50)));
            c.shape(
                ShapeKind::Glass,
                all,
                0.0,
                [clock, 0.48, 0.0, 0.0],
                Paint::vertical(rgba(deep, 0.60), rgb(0x3468f0)),
            );
            c.rect(all, 0.0, Paint::none().stroke(2.6, edge));
        };
        panel(c, vec2(30.0, fill), left, |c| glass(c, 30.0, 0x0e1a78));
        panel(c, vec2(size.x, fill), face, |c| {
            glass(c, size.x, 0x1c2088);
            for i in 0..self.lit {
                let pop = if i + 1 == self.lit { 1.0 + 0.9 * self.star_pop.pulse(0.0, 0.5) } else { 1.0 };
                let middle = (lines[5 - i] + lines[6 - i]) / 2.0 + 2.0;
                c.star(
                    vec2(50.0, middle - (size.y - fill)),
                    31.0 * pop,
                    Paint::vertical(rgb(0xffffff), rgb(0x9fd4ff)).glow(18.0, rgba(0x4a9cff, 0.9)),
                );
            }
        });
        let back = left[0] - face[0];
        c.scope(|c| {
            let at = (left[0] + face[1]) / 2.0;
            c.scale_at(at, 1.0, 0.45);
            c.light(at, 85.0, rgba(0x4a9cff, 0.8));
        });
        panel(c, vec2(100.0, 20.0), [left[0], face[1] + back * 0.9, face[1], face[0]], |c| {
            c.rect(Rect::new(0.0, 0.0, 100.0, 20.0), 0.0, rgb(0xf4fcff))
        });
    }

    fn popup(&self, c: &mut Canvas, fonts: &mut Fonts) {
        let Some(p) = &self.popup else { return };
        let enter = p.t.ease(0.0, 0.22, Ease::OutBack);
        let leave = p.t.ease(1.35, 0.3, Ease::InCubic);
        let at = vec2(960.0, 415.0);
        c.scope(|c| {
            c.fade((1.0 - leave) * p.t.ease(0.0, 0.1, Ease::Linear));
            if p.euphoria {
                let mut last: Option<Vec2> = None;
                for i in 0..=90 {
                    let x = (i as f32 / 90.0 - 0.5) * 2.0;
                    let envelope = (1.0 - x * x).max(0.0);
                    let y = 60.0 * envelope.sqrt() * (x * 11.0 - self.clock * 9.0).sin();
                    let q = at + vec2(x * 205.0 * enter, y - 16.0);
                    if let Some(l) = last {
                        let color = rgb(0x2a7cff).mix(rgb(0x9a4cff), i as f32 / 90.0).fade(envelope);
                        c.line(l, q, 3.2, Paint::from(color.mix(Color::WHITE, 0.45)).glow(11.0, color.fade(0.16)));
                    }
                    last = Some(q);
                }
            }
            let s = 1.6 - 0.6 * enter + 0.25 * leave;
            c.scale_at(at, s, s);
            let paint = Paint::vertical(rgb(0xe6e4dc), rgb(0xc4c2ba)).shadow(3.0, 5.0, 6.0, rgba(0, 0.9));
            c.text(fonts, Face::Bold, &p.text, at + vec2(0.0, 18.0), 46.0, Align::Center, paint);
        });
    }

    fn song_tag(&self, c: &mut Canvas, fonts: &mut Fonts, stay: bool) {
        const RIGHT: f32 = 1763.0;
        // 3 s is between arriving and leaving, so all of it shows.
        let t = if stay { Timeline { t: 3.0 } } else { self.tag_time };
        let gone = t.ease(6.0, 0.35, Ease::InCubic);
        if gone >= 1.0 {
            return;
        }
        // Each box wipes in from the right, one after another, and out again.
        let mut i = 0;
        let mut wipe = |c: &mut Canvas, r: Rect, draw: &mut dyn FnMut(&mut Canvas, Rect)| {
            let k = t.stagger(i, 0.6, 0.09, 0.4, Ease::OutQuint) * (1.0 - gone);
            i += 1;
            c.scope(|c| {
                c.clip(Rect::new(r.right() - r.w * k, r.y, r.w * k, r.h));
                c.translate(60.0 * (1.0 - k), 0.0);
                draw(c, r);
            });
        };
        let w = fonts.width(Face::Bold, "now playing", 33.0) + 28.0;
        wipe(c, Rect::new(RIGHT - w, 309.0, w, 41.0), &mut |c, r| {
            c.rect(r.grow(1.0), 0.0, theme::LIME);
            c.text(
                fonts,
                Face::Bold,
                "now playing",
                vec2(r.right() - 14.0, r.bottom() - 10.0),
                33.0,
                Align::Right,
                rgb(0x1a1a14),
            );
        });
        let mut y = 353.0;
        for (n, (artist, title)) in self.tag.tracks.iter().enumerate() {
            if n > 0 {
                wipe(c, Rect::new(RIGHT - 40.0, y, 40.0, 30.0), &mut |c, r| {
                    c.rect(r, 0.0, theme::LIME);
                    c.text(
                        fonts,
                        Face::Digits,
                        &icon::SWAP.to_string(),
                        vec2(r.center().x, r.bottom() - 2.0),
                        26.0,
                        Align::Center,
                        rgb(0x1a1a14),
                    );
                });
                y += 33.0;
            }
            for (text, face, size) in [(artist, Face::Bold, 31.0), (title, Face::Regular, 29.0)] {
                if text.is_empty() {
                    continue;
                }
                let text = fonts.fit(face, text, size, 560.0);
                let w = fonts.width(face, &text, size) + 28.0;
                wipe(c, Rect::new(RIGHT - w, y, w, 39.0), &mut |c, r| {
                    c.rect(r, 0.0, rgb(0x0c0c0c));
                    c.text(
                        fonts,
                        face,
                        &text,
                        vec2(r.right() - 14.0, r.bottom() - 11.0),
                        size,
                        Align::Right,
                        if face == Face::Bold { rgb(0xd8d8d6) } else { rgb(0xa9a9a7) },
                    );
                });
                y += 40.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, Lane, Note, NoteKind, PPQ, Rules, TempoMap, perfect_run};

    #[test]
    fn the_meter_lights_every_star_that_is_earned() {
        let notes = (2..40).map(|i| Note { tick: i * PPQ, lane: Lane::Red, kind: NoteKind::Tap }).collect();
        let chart = Chart { notes, ..Default::default() }.compile(&TempoMap::constant(120.0, 0.0)).unwrap();
        let chart = std::sync::Arc::new(chart);
        let mut s = Session::new(chart.clone(), Rules::default());
        let mut hud = Hud::new(SongTag { tracks: vec![] });
        for input in perfect_run(&chart) {
            s.input(input);
            hud.update(1.0 / 60.0, &s);
            assert_eq!(hud.lit, s.stats().stars as usize);
            assert!(hud.lit == 5 || s.beyond_stars() == 0.0);
        }
        s.advance(chart.end + 1.0);
        assert_eq!(s.beyond_stars(), 1.0, "a flawless run fills the last cell");
        // However long it has, the level stays below the top.
        (0..600).for_each(|_| hud.update(1.0 / 60.0, &s));
        assert_eq!(hud.lit, 5);
        assert!((5.99..=6.0).contains(&hud.stars));
    }
}
