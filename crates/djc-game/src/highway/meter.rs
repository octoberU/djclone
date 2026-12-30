//! The combo blocks and euphoria bar standing on the inner edge of the record.

use super::draw::on_record;
use djc_core::Session;
use djc_ui::anim::Spring;
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Pattern, Rect, ShapeKind, Vec2, homography, rgb, rgba, vec2};

const BLOCKS: usize = 8;

/// The edges of the combo blocks and of the euphoria bar as (height, left, right), measured in the reference.
type Edges = [(f32, f32, f32)];
const COMBO: [(f32, f32, f32); 9] = [
    (775.4, 1207.5, 1237.5),
    (807.5, 1217.5, 1248.0),
    (840.8, 1225.8, 1258.3),
    (874.0, 1237.5, 1270.0),
    (907.5, 1250.0, 1284.0),
    (940.0, 1263.3, 1297.5),
    (973.0, 1276.7, 1312.5),
    (1006.7, 1290.4, 1327.0),
    (1041.0, 1304.5, 1342.0),
];
const EUPHORIA: [(f32, f32, f32); 4] =
    [(777.5, 1244.6, 1267.5), (864.0, 1275.8, 1298.0), (954.0, 1312.5, 1336.0), (1037.0, 1353.5, 1377.0)];
/// How far the front of a block and of the bar shows below its top.
const LIP: f32 = 10.0;

fn at(edges: &Edges, y: f32) -> (f32, f32) {
    let i = edges.partition_point(|e| e.0 <= y).clamp(1, edges.len() - 1);
    let (a, b) = (edges[i - 1], edges[i]);
    let k = (y - a.0) / (b.0 - a.0);
    (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}

/// Draws in a flat box laid over the part of a meter between two heights, `drop` below its top.
fn slab(c: &mut Canvas, edges: &Edges, (from, to): (f32, f32), drop: f32, size: Vec2, draw: impl FnOnce(&mut Canvas)) {
    let (a, b) = (at(edges, from), at(edges, to));
    let corners = [vec2(a.0, from + drop), vec2(a.1, from + drop), vec2(b.1, to + drop), vec2(b.0, to + drop)];
    c.scope(|c| {
        c.transform(homography(Rect::new(0.0, 0.0, size.x, size.y), corners));
        draw(c);
    });
}

/// The colors here are those of the first player. The second one has orange, which is blue with two channels swapped,
/// and a little more yellow.
fn team(second: bool) -> impl Fn(Color) -> Color + Copy {
    move |c| if second { Color { r: c.b, g: c.g + (c.b - c.g).max(0.0) * 0.16, b: c.r, ..c } } else { c }
}

pub struct Meter {
    /// Brightness of each block, 0 to 1.
    lit: [f32; BLOCKS],
    fill: Spring,
    clock: f32,
    multiplier: u32,
    pop: f32,
    /// Belongs to the second of two players.
    pub second: bool,
    /// How much of the streak that earns a rewind is there, in battles.
    pub earned: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            lit: [0.0; BLOCKS],
            fill: Spring::new(0.0, 3.0, 0.8),
            clock: 0.0,
            multiplier: 1,
            pop: 1.0,
            second: false,
            earned: 0.0,
        }
    }
}

impl Meter {
    pub fn update(&mut self, dt: f32, s: &Session) {
        self.clock += dt;
        let top = s.streak_multiplier() >= s.rules.max_multiplier;
        let filled = if top { BLOCKS } else { s.streak() as usize % BLOCKS };
        for (i, l) in self.lit.iter_mut().enumerate() {
            let target = (i < filled) as u8 as f32;
            *l += (target - *l) * (1.0 - (-dt * 18.0).exp());
        }
        // While euphoria burns, the bar shows what is left of it.
        self.fill.target =
            if s.euphoria_active() { (s.euphoria_left() / s.rules.euphoria_beats) as f32 } else { s.bars() as f32 };
        self.fill.tick(dt);
        self.pop += dt;
        if s.multiplier() != self.multiplier {
            self.pop = 0.0;
            self.multiplier = s.multiplier();
        }
    }

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, s: &Session) {
        let team = team(self.second);
        self.euphoria(c, s);
        self.combo(c, s);
        if self.multiplier > 1 {
            let bounce = 1.0 + 0.5 * (-self.pop * 9.0).exp();
            let at = vec2(1231.0, 746.0);
            c.scope(|c| {
                c.scale_at(at, bounce, bounce);
                let paint = if s.effect_turned() {
                    Paint::vertical(rgb(0xfff0c8), super::zones::ORANGE)
                } else if s.euphoria_active() {
                    Paint::vertical(rgb(0xffffff), team(rgb(0x7ce0ff)))
                } else {
                    Paint::vertical(team(rgb(0x7cc4ff)), team(rgb(0x2468f4)))
                };
                let paint = paint.glow(10.0, team(rgba(0x1a50ff, 0.55))).shadow(2.0, 3.0, 3.0, rgba(0, 0.9));
                c.text(
                    fonts,
                    Face::Digits,
                    &format!("x{}", self.multiplier),
                    at + vec2(0.0, 18.0),
                    40.0,
                    Align::Center,
                    paint,
                );
            });
        }
        let ready = s.rewinds() > 0;
        let glow = 0.65 + 0.35 * (self.clock * 7.0).sin();
        for i in (0..2).rev() {
            for layer in 0..10 {
                on_record(c, 4.812 - 0.040 * i as f32, 0.0345, 0.0022 * layer as f32, |c| {
                    c.rotate_at(Vec2::ZERO, std::f32::consts::PI);
                    let r = Rect::centered(Vec2::ZERO, 40.0, 27.0);
                    let top = layer == 9;
                    let paint = match (ready, top) {
                        (true, true) => Paint::horizontal(rgb(0xff5a14), rgb(0xffb060).scale(0.8 + 0.4 * glow))
                            .glow(16.0, rgba(0xff5a10, glow)),
                        (true, false) => rgb(0x7a2404).into(),
                        (false, true) => {
                            // Warms up from the first arrow to the second on the way to a rewind.
                            let warm = (self.earned * 2.0 - i as f32).clamp(0.0, 1.0) * 0.6;
                            Paint::horizontal(
                                rgb(0x363636).mix(rgb(0x7a2404), warm),
                                rgb(0x222222).mix(rgb(0xc85a20), warm),
                            )
                            .pattern(Pattern::Hatch(8.0, 0.03))
                        }
                        (false, false) => rgb(0x141414).into(),
                    };
                    c.shape(ShapeKind::Triangle, r, 0.0, [0.0; 4], paint);
                });
            }
        }
    }

    fn combo(&self, c: &mut Canvas, s: &Session) {
        let hot = s.euphoria_active();
        let team = team(self.second);
        let (light, deep, side) = if hot {
            (rgb(0xf4fdff), rgb(0x5cc8f4), rgb(0x1c74c0))
        } else {
            (rgb(0x74b0ff), rgb(0x3050f4), rgb(0x2430cc))
        };
        let (light, deep, side) = (team(light), team(deep), team(side));
        let size = vec2(60.0, 60.0);
        let all = Rect::new(0.0, 0.0, size.x, size.y);
        // Only the corner toward the player is round; the blocks sit close together.
        let shape = |c: &mut Canvas, paint: Paint| c.shape(ShapeKind::Corners, all, 0.0, [7.0, 5.0, 4.0, 25.0], paint);
        // From the far end, so nearer blocks cover the fronts of those behind them.
        for row in 0..BLOCKS {
            let lit = self.lit[BLOCKS - 1 - row];
            let (y, next) = (COMBO[row].0, COMBO[row + 1].0);
            let lip = LIP * (0.6 + 0.4 * row as f32 / 7.0);
            let span = (y, next - lip + 2.0);
            let front = rgb(0x1f1f1f).mix(side, lit);
            for layer in (1..=4).rev() {
                slab(c, &COMBO, span, lip * layer as f32 / 4.0, size, |c| shape(c, front.into()));
            }
            slab(c, &COMBO, span, 0.0, size, |c| {
                shape(
                    c,
                    Paint::vertical(rgb(0x2a2a2a), rgb(0x1a1a1a))
                        .pattern(Pattern::Hatch(11.0, 0.045))
                        .stroke(1.6, rgb(0x303030)),
                );
                if lit <= 0.01 {
                    return;
                }
                // Briefly brighter when it has just lit up.
                let fresh = (1.0 - lit).max(0.0) * 1.2;
                c.fade(lit);
                shape(
                    c,
                    Paint::from(deep)
                        .pattern(Pattern::Hatch(17.0, 0.10))
                        .stroke(2.2, deep.mix(light, 0.35))
                        .glow(8.0, side.fade(0.6)),
                );
                c.scope(|c| {
                    let middle = Rect::centered(all.center() + vec2(0.0, 2.0), 30.0, 26.0);
                    c.rect(middle, 13.0, Paint::from(light.mix(Color::WHITE, fresh).fade(0.85)).soft(17.0));
                });
            });
        }
    }

    fn euphoria(&self, c: &mut Canvas, s: &Session) {
        let team = team(self.second);
        let level = (self.fill.value / 3.0).clamp(0.0, 1.0);
        let (top, bottom) = (EUPHORIA[0].0, EUPHORIA[3].0);
        const WIDE: f32 = 40.0;
        // Each third is a straight piece, as in the reference.
        for i in 0..3 {
            let span = (EUPHORIA[i].0, EUPHORIA[i + 1].0);
            let size = vec2(WIDE, 150.0);
            let all = Rect::new(0.0, 0.0, size.x, size.y);
            if i == 2 {
                for layer in (1..=4).rev() {
                    slab(c, &EUPHORIA, span, LIP * layer as f32 / 4.0, size, |c| c.rect(all, 0.0, rgb(0x161616)));
                }
            }
            slab(c, &EUPHORIA, span, 0.0, size, |c| {
                c.rect(all, 0.0, Paint::from(rgb(0x222222)).pattern(Pattern::Hatch(9.0, 0.03)));
                // Lighter along the middle, to look round.
                c.rect(Rect::new(0.0, 0.0, 20.0, size.y), 0.0, Paint::horizontal(rgba(0, 0.55), rgba(0xffffff, 0.06)));
                c.rect(Rect::new(20.0, 0.0, 20.0, size.y), 0.0, Paint::horizontal(rgba(0xffffff, 0.06), rgba(0, 0.45)));
                if i > 0 {
                    c.rect(Rect::new(0.0, 0.0, size.x, 3.5), 0.0, rgb(0x060606));
                }
            });
        }
        if level < 0.005 {
            return;
        }
        // A glass box over the filled part.
        let from = bottom - (bottom - top) * level;
        let beat = if level > 0.99 || s.euphoria_active() { 0.5 + 0.5 * (self.clock * 6.0).sin() } else { 0.0 };
        let edge = team(rgb(0x48aaff)).scale(1.0 + 0.3 * beat);
        let far = at(&EUPHORIA, from);
        // The bar bends, so its box is cut where the pieces meet.
        let mut cuts: Vec<f32> =
            std::iter::once(from).chain(EUPHORIA[1..3].iter().map(|e| e.0).filter(|&y| y > from + 1.0)).collect();
        cuts.push(bottom);
        let outline = |c: &mut Canvas, points: &[Vec2]| {
            for p in points.windows(2) {
                c.line(
                    p[0],
                    p[1],
                    1.9,
                    Paint::from(edge).glow(7.0 + 6.0 * beat, team(rgba(0x1f6cff, 0.16 + 0.2 * beat))),
                );
            }
        };
        for w in cuts.windows(2) {
            let size = vec2(WIDE, (w[1] - w[0]) * 1.6);
            let all = Rect::new(0.0, 0.0, size.x, size.y);
            slab(c, &EUPHORIA, (w[0], w[1]), LIP, size, |c| c.rect(all, 0.0, team(rgb(0x0a1c78))));
            slab(c, &EUPHORIA, (w[0], w[1]), 0.0, size, |c| {
                c.shape(
                    ShapeKind::Glass,
                    all,
                    0.0,
                    [self.clock, 0.30, 0.0, 0.0],
                    Paint::vertical(team(rgba(0x0c2290, 0.80)), team(rgb(0x2060e0))),
                )
            });
        }
        let left: Vec<Vec2> = cuts.iter().map(|&y| vec2(at(&EUPHORIA, y).0, y)).collect();
        let right: Vec<Vec2> = cuts.iter().map(|&y| vec2(at(&EUPHORIA, y).1, y)).collect();
        let down = vec2(0.0, LIP);
        let (l, r) = (left[left.len() - 1], right[right.len() - 1]);
        let below: Vec<Vec2> = left.iter().map(|&p| p + down).collect();
        outline(c, &below);
        outline(c, &left);
        outline(c, &right);
        outline(c, &[left[0] + down, left[0], right[0]]);
        outline(c, &[l, r, r + down, l + down, l]);
        // Light spills onto the bar behind the box.
        c.scope(|c| {
            let p = vec2((far.0 + far.1) / 2.0, from - 4.0);
            c.scale_at(p, 1.0, 0.7);
            c.light(p, 30.0, team(rgba(0x2f86ff, 0.45)));
        });
        // Sound wave down the middle, redrawn 20 times a second.
        let n = ((bottom - from) / 5.2) as usize;
        let mut dice = super::effects::Dice::new((self.clock * 20.0) as u32 + 3);
        let wave: Vec<Vec2> = (0..=n)
            .map(|i| {
                let y = from + 5.0 + (bottom - from - 10.0) * i as f32 / n.max(1) as f32;
                let (l, r) = at(&EUPHORIA, y);
                let side = if i % 2 == 0 { -1.0 } else { 1.0 };
                vec2((l + r) / 2.0 + side * dice.range(1.5, 7.5), y)
            })
            .collect();
        for p in wave.windows(2) {
            c.line(p[0], p[1], 1.7, Paint::from(team(rgb(0xb4ecff))).glow(6.0, team(rgba(0x3aa0ff, 0.7))).additive());
        }
    }
}
