//! Sparks, lightning and light. Visual only: nothing here feeds back into play.

use super::camera::PLAY_ANGLE;
use super::draw::on_record;
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Vec2, icon, rgb, vec2};

/// Deterministic generator, so captures are repeatable.
#[derive(Clone, Copy)]
pub struct Dice(u32);

impl Dice {
    pub fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9) | 1)
    }
    pub fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
}

enum Look {
    Dot,
    Haze,
    Glyph,
}

struct Particle {
    look: Look,
    at: Vec2,
    velocity: Vec2,
    /// Exponential decay of the speed, per second.
    drag: f32,
    size: f32,
    angle: f32,
    spin: f32,
    age: f32,
    life: f32,
    color: Color,
}

struct Bolt {
    from: Vec2,
    to: Vec2,
    color: Color,
    age: f32,
    life: f32,
    seed: u32,
}

/// The flare on a receptor.
struct Flash {
    at: Vec2,
    color: Color,
    size: f32,
    age: f32,
    life: f32,
}

/// Light spreading over the record from a receptor.
struct Wave {
    radius: f32,
    color: Color,
    seed: u32,
    age: f32,
}

/// The wedge of light a crossfade throws off the side of the record.
struct Wedge {
    at: Vec2,
    side: f32,
    color: Color,
    age: f32,
}

const WAVE: f32 = 0.42;
const WEDGE: f32 = 0.22;
/// Cap on particles, to protect the frame rate.
const MOST: usize = 500;

pub struct Effects {
    particles: Vec<Particle>,
    bolts: Vec<Bolt>,
    flashes: Vec<Flash>,
    waves: Vec<Wave>,
    wedges: Vec<Wedge>,
    dice: Dice,
}

impl Default for Effects {
    fn default() -> Self {
        Self { particles: vec![], bolts: vec![], flashes: vec![], waves: vec![], wedges: vec![], dice: Dice::new(7) }
    }
}

impl Effects {
    pub fn update(&mut self, dt: f32) {
        for p in &mut self.particles {
            p.age += dt;
            p.at += p.velocity * dt;
            p.velocity *= (-p.drag * dt).exp();
            p.angle += p.spin * dt;
        }
        self.bolts.iter_mut().for_each(|b| b.age += dt);
        self.flashes.iter_mut().for_each(|b| b.age += dt);
        self.waves.iter_mut().for_each(|b| b.age += dt);
        self.wedges.iter_mut().for_each(|b| b.age += dt);
        self.particles.retain(|p| p.age < p.life);
        self.bolts.retain(|b| b.age < b.life);
        self.flashes.retain(|b| b.age < b.life);
        self.waves.retain(|b| b.age < WAVE);
        self.wedges.retain(|b| b.age < WEDGE);
    }

    fn add(&mut self, p: Particle) {
        if self.particles.len() < MOST {
            self.particles.push(p);
        }
    }

    fn seed(&mut self) -> u32 {
        (self.dice.unit() * 1e6) as u32
    }

    /// A note struck on the receptor at `at`, whose lane runs at `radius`.
    pub fn hit(&mut self, at: Vec2, radius: f32, color: Color) {
        self.flashes.push(Flash { at, color, size: 74.0, age: 0.0, life: 0.30 });
        let seed = self.seed();
        self.waves.push(Wave { radius, color, seed, age: 0.0 });
        self.arcs(at, 9, 125.0, color);
        self.dots(at, 12, color);
    }

    /// One of many quick taps.
    pub fn tap(&mut self, at: Vec2, radius: f32, color: Color) {
        self.flashes.push(Flash { at, color, size: 66.0, age: 0.0, life: 0.18 });
        let seed = self.seed();
        self.waves.push(Wave { radius, color, seed, age: 0.12 });
        self.arcs(at, 3, 80.0, color);
        self.dots(at, 6, color);
    }

    /// One stroke of a scratch.
    pub fn stroke(&mut self, at: Vec2, radius: f32, side: f32, color: Color) {
        self.flashes.push(Flash { at, color, size: 88.0, age: 0.0, life: 0.20 });
        let seed = self.seed();
        self.waves.push(Wave { radius, color, seed, age: 0.1 });
        self.arcs(at, 5, 135.0, color);
        for _ in 0..2 {
            self.spray(at, side, color);
        }
    }

    /// A crossfade made in time.
    pub fn slide(&mut self, at: Vec2, side: f32, color: Color) {
        self.wedges.push(Wedge { at, side, color, age: 0.0 });
        self.flashes.push(Flash { at, color, size: 48.0, age: 0.0, life: 0.26 });
        for i in 0..6 {
            let lift = self.dice.range(-34.0, 34.0);
            let far = self.dice.range(180.0, 330.0);
            self.bolt(at + vec2(0.0, lift * 0.3), at + vec2(side * far, lift), 0.18 + 0.035 * i as f32, color);
        }
    }

    /// Bright dots that rise in a cluster and slow down.
    fn dots(&mut self, at: Vec2, n: usize, color: Color) {
        for _ in 0..n {
            let mut d = self.dice;
            let p = Particle {
                look: Look::Dot,
                at: at + vec2(d.range(-26.0, 26.0), d.range(-34.0, 0.0)),
                velocity: vec2(d.range(-120.0, 70.0), d.range(-520.0, -190.0)),
                drag: 2.6,
                size: d.range(3.6, 6.6),
                angle: 0.0,
                spin: 0.0,
                age: 0.0,
                life: d.range(0.42, 0.72),
                color,
            };
            self.dice = d;
            self.add(p);
        }
    }

    /// Glitter that keeps coming off a knob while its lane is heard.
    pub fn glitter(&mut self, at: Vec2, color: Color) {
        for _ in 0..2 {
            let mut d = self.dice;
            let p = Particle {
                look: Look::Dot,
                at: at + vec2(d.range(-52.0, 52.0), d.range(-30.0, 6.0)),
                velocity: vec2(d.range(-70.0, 70.0), d.range(-230.0, -40.0)),
                drag: 3.0,
                size: d.range(1.8, 4.2),
                angle: 0.0,
                spin: 0.0,
                age: 0.0,
                life: d.range(0.25, 0.6),
                color: color.mix(Color::WHITE, d.range(0.2, 0.8)),
            };
            self.dice = d;
            self.add(p);
        }
    }

    /// The arrows and colored haze of a scratch. `side` is the direction they fly.
    pub fn spray(&mut self, at: Vec2, side: f32, color: Color) {
        for i in 0..5 {
            let mut d = self.dice;
            let glyph = i < 2;
            // Everything flies up and off the record.
            let aim = Vec2::from_angle(-1.571 + side * d.range(0.25, 1.05)) * d.range(230.0, 560.0);
            let p = Particle {
                look: if glyph { Look::Glyph } else { Look::Haze },
                at: at + vec2(d.range(-20.0, 20.0), d.range(-34.0, 4.0)),
                velocity: aim,
                drag: 2.0,
                size: if glyph { d.range(20.0, 44.0) } else { d.range(7.0, 34.0) },
                angle: d.range(-0.8, 0.8),
                spin: d.range(-1.5, 1.5),
                age: 0.0,
                life: d.range(0.35, 0.75),
                color,
            };
            self.dice = d;
            self.add(p);
        }
    }

    pub fn bolt(&mut self, from: Vec2, to: Vec2, life: f32, color: Color) {
        let seed = self.seed();
        self.bolts.push(Bolt { from, to, color, age: 0.0, life, seed });
    }

    /// Lightning up and away from a point.
    pub fn arcs(&mut self, at: Vec2, n: usize, reach: f32, color: Color) {
        for _ in 0..n {
            let aim = Vec2::from_angle(-1.571 + self.dice.range(-1.35, 1.35)) * vec2(1.15, 1.0);
            let from = at + aim * 22.0;
            let to = at + aim * reach * self.dice.range(0.5, 1.0);
            let life = self.dice.range(0.10, 0.27);
            self.bolt(from, to, life, color);
        }
    }

    /// Lightning that loops along an edge of the record.
    pub fn crawl(&mut self, radius: f32, color: Color) {
        let start = self.dice.range(PLAY_ANGLE - 0.02, 0.26);
        let ends = [start, start + self.dice.range(0.03, 0.09)].map(|a| super::camera::screen(radius, a, 0.0));
        self.bolt(ends[0], ends[1], self.dice.clone().range(0.10, 0.22), color);
    }

    /// Light on the record itself, which notes pass over.
    pub fn draw_under(&self, c: &mut Canvas) {
        for w in &self.waves {
            let t = w.age / WAVE;
            let k = (1.0 - t).powf(1.4);
            let size = 56.0 + 44.0 * (1.0 - (1.0 - t).powi(2));
            on_record(c, w.radius, PLAY_ANGLE, 0.0, |c| {
                c.circle(Vec2::ZERO, size, Paint::from(w.color.fade(0.30 * k)).soft(5.0).additive());
                c.circle(Vec2::ZERO, size * 0.72, Paint::from(w.color.fade(0.24 * k)).soft(18.0).additive());
                let mut d = Dice::new(w.seed);
                for i in 0..26 {
                    let aim = Vec2::from_angle((i as f32 + d.range(-0.4, 0.4)) * std::f32::consts::TAU / 26.0);
                    c.line(
                        aim * size * d.range(0.35, 0.6),
                        aim * size * d.range(0.8, 0.98),
                        d.range(1.5, 5.0),
                        Paint::from(w.color.fade(0.30 * k * d.unit())).soft(1.5).additive(),
                    );
                }
                // Highlight on the rim of the receptor.
                let rim = (1.0 - w.age / 0.26).max(0.0);
                c.circle(
                    Vec2::ZERO,
                    52.0,
                    Paint::none()
                        .stroke(9.0, w.color.mix(Color::WHITE, 0.55).fade(rim))
                        .glow(16.0, w.color.fade(rim))
                        .additive(),
                );
            });
        }
        for w in &self.wedges {
            let t = w.age / WEDGE;
            let far = w.at.x + w.side * (70.0 + 330.0 * t);
            for i in 0..5 {
                let y = w.at.y + (i as f32 - 2.0) * 13.0;
                let tip = far - w.side * (i as f32 - 2.0).abs() * 13.0;
                let tail = tip - w.side * 130.0 * (1.0 - 0.5 * t);
                c.line(
                    vec2(tail, y),
                    vec2(tip, y),
                    15.0,
                    Paint::from(w.color.fade(0.8 * (1.0 - t))).soft(3.0).additive(),
                );
            }
        }
    }

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts) {
        for b in &self.flashes {
            let k = 1.0 - b.age / b.life;
            // White at first, then the color takes over from the outside.
            let white = (1.0 - b.age / 0.05).clamp(0.0, 1.0);
            c.scope(|c| {
                c.scale_at(b.at, 1.0, 0.78);
                c.light(b.at, b.size * 1.35, b.color.fade(0.60 * k));
                c.circle(b.at, b.size * 0.66, Paint::from(Color::WHITE.fade(white)).soft(7.0));
                c.light(b.at, b.size * 0.62, b.color.mix(Color::WHITE, 0.45).fade(k));
                c.light(b.at, b.size * 0.36, Color::WHITE.scale(1.5).fade(k.sqrt()));
            });
        }
        for p in &self.particles {
            let k = 1.0 - p.age / p.life;
            let fade = (k * 2.2).min(1.0);
            match p.look {
                Look::Dot => {
                    c.light(p.at, p.size * 2.6, p.color.fade(0.8 * fade));
                    c.circle(
                        p.at,
                        p.size * (0.55 + 0.45 * k),
                        Paint::from(p.color.mix(Color::WHITE, 0.45).fade(fade)).soft(1.2),
                    );
                }
                Look::Haze => c.light(p.at, p.size * (1.5 - 0.5 * k), p.color.fade(0.5 * k)),
                Look::Glyph => c.scope(|c| {
                    c.rotate_at(p.at, p.angle);
                    let text = icon::SCRATCH.to_string();
                    c.text(
                        fonts,
                        Face::Digits,
                        &text,
                        p.at + vec2(0.0, p.size * 0.5),
                        p.size,
                        Align::Center,
                        rgb(0xffffff).fade(k.powf(0.7) * 0.9),
                    );
                }),
            }
        }
        for b in &self.bolts {
            // A new path 34 times a second.
            let mut dice = Dice::new(b.seed + (b.age * 34.0) as u32 * 101);
            let k = 1.0 - b.age / b.life;
            let to = b.from.lerp(b.to, 0.55 + 0.45 * k);
            fork(c, b.from, to, 0.20, 5, 1.4, b.color.fade(k.sqrt()), &mut dice);
        }
    }
}

/// Draws a jagged line by repeatedly displacing midpoints, with thinner side branches.
fn fork(c: &mut Canvas, from: Vec2, to: Vec2, rough: f32, depth: u32, width: f32, color: Color, dice: &mut Dice) {
    let mut pts = vec![from, to];
    for _ in 0..depth {
        let mut next = Vec::with_capacity(pts.len() * 2);
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push(a);
            next.push((a + b) / 2.0 + (b - a).perp() * dice.range(-rough, rough));
        }
        next.push(pts[pts.len() - 1]);
        pts = next;
    }
    let paint = Paint::from(color.mix(Color::WHITE, 0.6)).glow(width * 4.5, color.fade(0.55)).additive();
    for w in pts.windows(2) {
        c.line(w[0], w[1], width, paint);
    }
    if depth >= 5 {
        for _ in 0..2 {
            let a = pts[(dice.range(0.2, 0.7) * pts.len() as f32) as usize];
            let b = a + (to - from).rotate(Vec2::from_angle(dice.range(-0.9, 0.9))) * dice.range(0.2, 0.45);
            fork(c, a, b, rough, 3, width * 0.55, color.fade(0.7), dice);
        }
    }
}
