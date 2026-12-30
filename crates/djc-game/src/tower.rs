//! The tower between two players. Whoever fills their side to the top has won.

use crate::highway::palette::TEAMS;
use crate::hud::{carbon, panel};
use djc_core::Battle;
use djc_core::battle::Mode;
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Pattern, Rect, ShapeKind, Vec2, rgb, rgba, vec2};

/// Corners of both faces: from the outer edge to the edge in the middle, at the bottom and at the top.
const FACES: [[Vec2; 4]; 2] = [
    [vec2(897.0, 984.0), vec2(953.0, 1008.0), vec2(885.0, 552.0), vec2(955.0, 540.0)],
    [vec2(1015.0, 984.0), vec2(957.0, 1008.0), vec2(1027.0, 552.0), vec2(955.0, 540.0)],
];
/// Size of a face in its own space.
const SIZE: Vec2 = vec2(100.0, 640.0);
/// Seconds that light takes from a record to the tower.
const FLIGHT: f32 = 0.45;

#[derive(Default)]
pub struct Tower {
    /// Height of each side and of the empty tower, 0 to 1.
    shown: [f32; 2],
    full: f32,
    /// Leans towards -1 for the first player and 1 for the second.
    lead: f32,
    /// Seconds since a side last won something.
    won: [Option<f32>; 2],
    clock: f32,
}

/// A place on a face: `u` from the outside to the middle, `v` from the bottom to the top.
fn place(who: usize, u: f32, v: f32) -> Vec2 {
    let f = &FACES[who];
    // The upper end is closer.
    let v = v * (0.90 + 0.10 * v);
    f[0].lerp(f[1], u).lerp(f[2].lerp(f[3], u), v)
}

/// The part of a face between two heights, from its top left corner on, for [`panel`].
fn part(who: usize, from: f32, to: f32) -> [Vec2; 4] {
    let [out, mid] = [0.0, 1.0].map(|u| [place(who, u, to), place(who, u, from)]);
    let (l, r) = if who == 0 { (out, mid) } else { (mid, out) };
    [l[0], r[0], r[1], l[1]]
}

impl Tower {
    /// Light flies from the winner's record to the tower.
    pub fn win(&mut self, who: usize) {
        self.won[who] = Some(0.0);
    }

    /// Cells of the empty tower at the start, and those that are left of it.
    fn cells(battle: &Battle) -> (f32, f32) {
        match battle.mode {
            Mode::Checkpoint | Mode::DjBattle => ((battle.marks().len() / 2 + 1) as f32, battle.needed().max(1) as f32),
            Mode::Stars | Mode::PowerDecks => (5.0, 5.0),
            Mode::Streak | Mode::Accumulator => (6.0, 6.0),
        }
    }

    pub fn update(&mut self, dt: f32, battle: &Battle) {
        self.clock += dt;
        let toward = |v: &mut f32, to: f32, rate: f32| *v += (to - *v) * (1.0 - (-dt * rate).exp());
        let (all, left) = Self::cells(battle);
        if self.full == 0.0 {
            self.full = 1.0;
        }
        toward(&mut self.full, left / all, 3.0);
        for who in 0..2 {
            if let Some(t) = &mut self.won[who] {
                *t += dt;
            }
            // Grows when the light has arrived.
            if self.won[who].is_none_or(|t| t > FLIGHT) {
                toward(&mut self.shown[who], battle.height(who) * left / all, 7.0);
            }
        }
        let lead = battle.leads(1) as i32 - battle.leads(0) as i32;
        toward(&mut self.lead, lead as f32, 4.0);
    }

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, battle: &Battle) {
        let (all, _) = Self::cells(battle);
        c.ellipse(vec2(955.0, 1000.0), 110.0, 26.0, Paint::from(rgba(0, 0.6)).soft(26.0));
        let tint = TEAMS[(self.lead > 0.0) as usize];
        for who in 0..2 {
            let shade = |v: u32| rgb(v).mix(tint.scale(0.30), 0.55 * self.lead.abs());
            let base = carbon(0, 0);
            let paint = Paint { fill: Paint::vertical(shade(0x343438), shade(0x101013)).fill, ..base };
            let paint = if who == 0 {
                paint
            } else {
                Paint { fill: Paint::vertical(shade(0x28282c), shade(0x0a0a0c)).fill, ..base }
            };
            let h = SIZE.y * self.full;
            panel(c, vec2(SIZE.x, h), part(who, 0.0, self.full), |c| {
                c.rect(Rect::new(0.0, 0.0, SIZE.x, h), 0.0, paint.stroke(1.5, rgb(0x050506)));
                for i in 1..all as i32 {
                    let y = h - SIZE.y * i as f32 / all;
                    if y > 4.0 {
                        c.rect(Rect::new(0.0, y, SIZE.x, 3.0), 0.0, rgb(0x050506));
                        c.rect(Rect::new(0.0, y + 3.0, SIZE.x, 1.6), 0.0, rgba(0xffffff, 0.09));
                    }
                }
            });
        }
        // The lower side first, so the glow of the higher one lies over it.
        let first = (self.shown[0] > self.shown[1]) as usize;
        for who in [first, 1 - first] {
            self.side(c, who, all, battle.mode.stars());
        }
        if battle.mode.banks() {
            for (who, team) in TEAMS.into_iter().enumerate() {
                let at = place(who, 0.5, self.shown[who]) + vec2(0.0, -26.0);
                let paint = Paint::from(Color::WHITE).glow(10.0, team.fade(0.9)).shadow(2.0, 3.0, 3.0, rgba(0, 0.9));
                c.text(fonts, Face::Digits, &battle.banked(who).to_string(), at, 34.0, Align::Center, paint);
                self.streak(c, fonts, battle, who);
            }
        }
        for who in 0..2 {
            self.flight(c, who);
        }
    }

    /// The streak that is not banked yet, on a small sign over the tower.
    fn streak(&self, c: &mut Canvas, fonts: &mut Fonts, battle: &Battle, who: usize) {
        let streak = battle.sides[who].streak();
        let r = Rect::centered(vec2(if who == 0 { 909.0 } else { 1001.0 }, 500.0), 84.0, 42.0);
        c.rect(r, 3.0, Paint::from(rgb(0x0b0b0d)).stroke(2.0, TEAMS[who]).glow(8.0, TEAMS[who].fade(0.4)));
        c.text(
            fonts,
            Face::Digits,
            &streak.to_string(),
            r.center() + vec2(0.0, 11.0),
            29.0,
            Align::Center,
            Color::WHITE.fade(if streak == 0 { 0.35 } else { 1.0 }),
        );
    }

    /// A block of glass with light inside, in the color of its player.
    fn side(&self, c: &mut Canvas, who: usize, cells: f32, stars: bool) {
        let top = self.shown[who].max(0.022);
        let team = TEAMS[who];
        // It stands a little in front of the tower.
        let mut q = part(who, 0.0, top);
        let out = if who == 0 { [0, 3] } else { [1, 2] };
        out.iter().for_each(|&i| q[i].x += if who == 0 { -6.0 } else { 6.0 });
        q[2].y += 4.0;
        q[3].y += 4.0;
        let flash = self.won[who].filter(|t| *t > FLIGHT).map_or(0.0, |t| (-(t - FLIGHT) * 3.5).exp());
        let size = vec2(SIZE.x, SIZE.y * top);
        let all = Rect::new(0.0, 0.0, size.x, size.y);
        let edge = team.mix(Color::WHITE, 0.30 + 0.5 * flash);
        panel(c, size, q, |c| {
            c.rect(all, 0.0, Paint::from(team.scale(0.10).fade(0.94)).glow(20.0 + 30.0 * flash, team.fade(0.40)));
            c.shape(
                ShapeKind::Glass,
                all,
                0.0,
                [self.clock + 9.0 * who as f32, 0.40, 0.0, 0.0],
                Paint::vertical(team.scale(0.16).fade(0.7), team.scale(0.30)).pattern(Pattern::Hatch(9.0, 0.05)),
            );
            if flash > 0.0 {
                c.rect(all, 0.0, Paint::from(Color::WHITE.fade(0.5 * flash)));
            }
            let cell = SIZE.y / cells;
            for i in 1..=cells as i32 {
                let y = size.y - cell * i as f32;
                if y > 6.0 {
                    c.rect(Rect::new(0.0, y - 1.5, size.x, 3.0), 0.0, edge.fade(0.55));
                }
                if stars && y > -3.0 {
                    let at = vec2(size.x / 2.0, y + cell / 2.0);
                    c.star(at, 25.0, Paint::from(Color::WHITE).glow(12.0, team.fade(0.9)));
                }
            }
            c.rect(Rect::new(size.x / 2.0 - 1.0, 0.0, 2.0, size.y), 0.0, edge.fade(if stars { 0.0 } else { 0.30 }));
            c.rect(all, 0.0, Paint::none().stroke(3.4, edge).glow(9.0, team.fade(0.8)));
        });
        // Its bright top.
        let back = vec2(if who == 0 { 13.0 } else { -13.0 }, -11.0);
        let (a, b) = (q[0], q[1]);
        panel(c, vec2(100.0, 20.0), [a + back, b + back, b, a], |c| {
            c.rect(
                Rect::new(0.0, 0.0, 100.0, 20.0),
                0.0,
                Paint::from(team.mix(Color::WHITE, 0.88)).glow(12.0, team.fade(0.9)),
            );
        });
    }

    fn flight(&self, c: &mut Canvas, who: usize) {
        let Some(t) = self.won[who].filter(|t| *t < FLIGHT + 0.25) else { return };
        let from = vec2(if who == 0 { 520.0 } else { 1340.0 }, 760.0);
        let to = place(who, 0.5, self.shown[who]);
        let bend = (from + to) / 2.0 + vec2(0.0, -170.0);
        let at = |k: f32| from.lerp(bend, k).lerp(bend.lerp(to, k), k);
        const STEPS: i32 = 26;
        let head = t / FLIGHT;
        for i in 0..STEPS {
            let k = |i: i32| (head - 0.45 * i as f32 / STEPS as f32).clamp(0.0, 1.0);
            let (a, b) = (at(k(i)), at(k(i + 1)));
            if a.distance(b) < 0.5 {
                continue;
            }
            let left = 1.0 - i as f32 / STEPS as f32;
            let color = TEAMS[who].mix(Color::WHITE, 0.6 * left);
            c.line(
                a,
                b,
                2.0 + 9.0 * left,
                Paint::from(color.fade(left)).glow(16.0 * left, TEAMS[who].fade(0.6 * left)).additive(),
            );
        }
        if head < 1.0 {
            c.light(at(head), 70.0, TEAMS[who].fade(0.9));
        } else {
            c.light(to, 160.0, TEAMS[who].mix(Color::WHITE, 0.4).fade(1.0 - (t - FLIGHT) / 0.25));
        }
    }
}
