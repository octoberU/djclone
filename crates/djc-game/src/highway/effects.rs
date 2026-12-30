//! Sparks, lightning and light. Visual only: nothing here feeds back into play.

use super::camera::{self, PLAY_ANGLE};
use super::draw::{ALONG, on_record};
use djc_core::ScratchDir;
use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Rect, Vec2, icon, rgb, vec2};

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
    Streak,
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
const FLARE: f32 = 0.15;
/// Cap on particles, to protect the frame rate.
const MOST: usize = 500;

/// One moving reflection per platter. Reversals redirect the same light
/// immediately, even when there isn't a new scoring step.
#[derive(Default)]
struct Contact {
    dir: Option<ScratchDir>,
    intensity: f32,
    travel: f32,
    spray_wait: f32,
    glyph_wait: f32,
}

impl Contact {
    fn update(&mut self, dt: f32) {
        self.spray_wait -= dt;
        self.glyph_wait -= dt;
        self.intensity = (self.intensity - dt / 0.16).max(0.0);
        self.travel = (self.travel + dt / 0.095).min(1.0);
    }

    fn touch(&mut self, dir: ScratchDir) -> bool {
        let fresh = self.dir != Some(dir) || self.intensity == 0.0;
        if fresh {
            self.dir = Some(dir);
            self.travel = 0.0;
            self.intensity = 1.0;
        } else {
            self.intensity = self.intensity.max(0.55);
        }
        if !fresh && self.spray_wait > 0.0 {
            return false;
        }
        self.spray_wait = self.spray_wait.clamp(-0.012, 0.0) + 0.028;
        true
    }
}

/// The glow over the near end of a scratch strip, while the player is on it.
#[derive(Default)]
struct Heat {
    /// At half as soon as the strip arrives, then follows the speed of the hand up to 1.
    level: f32,
    /// Distance turned. It moves the flames, so they stand still and go back with the hand.
    turned: f32,
    /// 1 right after a stroke has scored, a little less when the strip arrives.
    flare: f32,
}

pub struct Effects {
    heat: [Heat; 2],
    particles: Vec<Particle>,
    contact: [Contact; 2],
    bolts: Vec<Bolt>,
    flashes: Vec<Flash>,
    waves: Vec<Wave>,
    wedges: Vec<Wedge>,
    dice: Dice,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            heat: Default::default(),
            contact: Default::default(),
            particles: vec![],
            bolts: vec![],
            flashes: vec![],
            waves: vec![],
            wedges: vec![],
            dice: Dice::new(7),
        }
    }
}

impl Effects {
    pub fn update(&mut self, dt: f32) {
        self.contact.iter_mut().for_each(|s| s.update(dt));
        self.heat.iter_mut().for_each(|h| h.flare = (h.flare - dt / FLARE).max(0.0));
        for p in &mut self.particles {
            p.angle += p.spin * dt;
            p.age += dt;
            p.at += p.velocity * dt;
            p.velocity *= (-p.drag * dt).exp();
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

    /// One impact per judged stroke. The flash sits over the scratch strip,
    /// while its wave spreads underneath and the fan leaves the next cue clear.
    pub fn stroke(&mut self, at: Vec2, radius: f32, side: f32, dir: ScratchDir, color: Color) {
        self.flashes.push(Flash { at, color, size: 42.0, age: 0.0, life: 0.105 });
        let seed = self.seed();
        self.waves.push(Wave { radius, color: color.fade(0.48), seed, age: 0.04 });
        let edge = at + vec2(side * 43.0, 0.0);
        for i in -1..=1 {
            let aim = fan(side, dir, i as f32 * 0.52);
            let tip = edge + aim * self.dice.range(105.0, 172.0);
            let life = self.dice.range(0.085, 0.15);
            self.bolt(edge, tip, life, color.fade(0.5));
        }
        self.sparks(at, side, dir, color, 7, 1.0);
        self.spray(radius, side, dir, color);
        self.contact[usize::from(side > 0.0)].intensity = 1.0;
        self.heat[usize::from(side > 0.0)].flare = 1.0;
        self.embers(radius, dir, color, 10);
    }

    /// Start across the face of the strip and follow the stroke, leaving
    /// room for the next arrow above the contact point.
    fn embers(&mut self, radius: f32, dir: ScratchDir, color: Color, count: usize) {
        let mut d = self.dice;
        let up = dir == ScratchDir::Up;
        for j in 0..count {
            let x = (j as f32 + d.unit()) / count as f32 - 0.5;
            let angle = PLAY_ANGLE + (if up { 28.0 } else { 82.0 } + d.range(-18.0, 18.0)) / ALONG;
            self.add(Particle {
                look: Look::Dot,
                at: camera::screen(radius - x * 0.1, angle, 0.016),
                velocity: vec2(x * 540.0 + d.range(-100.0, 100.0), d.range(300.0, 990.0) * if up { -1.0 } else { 1.0 }),
                drag: 6.0,
                size: d.range(1.6, 4.2),
                angle: 0.0,
                spin: 0.0,
                age: 0.0,
                life: d.range(0.10, 0.21),
                color,
            });
        }
        self.dice = d;
    }

    fn sparks(&mut self, at: Vec2, side: f32, dir: ScratchDir, color: Color, count: usize, power: f32) {
        let mut d = self.dice;
        // Space the rays across the fan so random clusters never wash out the knob.
        for j in 0..count {
            let offset = (j as f32 + d.range(0.15, 0.85)) / count as f32;
            let aim = fan(side, dir, (offset - 0.5) * 1.85);
            self.add(Particle {
                look: Look::Streak,
                at: at + vec2(side * d.range(35.0, 70.0), d.range(-26.0, 26.0)),
                velocity: aim * d.range(920.0, 1820.0) * power,
                drag: d.range(3.8, 6.2),
                size: d.range(1.6, 3.6),
                angle: 0.0,
                spin: 0.0,
                age: 0.0,
                life: d.range(0.16, 0.32),
                color,
            });
        }
        self.dice = d;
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
                angle: 0.0,
                spin: 0.0,
                at: at + vec2(d.range(-26.0, 26.0), d.range(-34.0, 0.0)),
                velocity: vec2(d.range(-120.0, 70.0), d.range(-520.0, -190.0)),
                drag: 2.6,
                size: d.range(3.6, 6.6),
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
                angle: 0.0,
                spin: 0.0,
                at: at + vec2(d.range(-52.0, 52.0), d.range(-30.0, 6.0)),
                velocity: vec2(d.range(-70.0, 70.0), d.range(-230.0, -40.0)),
                drag: 3.0,
                size: d.range(1.8, 4.2),
                age: 0.0,
                life: d.range(0.25, 0.6),
                color: color.mix(Color::WHITE, d.range(0.2, 0.8)),
            };
            self.dice = d;
            self.add(p);
        }
    }

    /// A lighter stream between hits and during free scratches. Sensor
    /// reports and scored strokes share one emission clock per side.
    pub fn spray(&mut self, radius: f32, side: f32, dir: ScratchDir, color: Color) {
        let i = usize::from(side > 0.0);
        if !self.contact[i].touch(dir) {
            return;
        }
        let at = camera::screen(radius, PLAY_ANGLE + 48.0 / ALONG, 0.016);
        self.embers(radius, dir, color, 5);
        self.sparks(at, side, dir, color, 2, 0.53);
        let glyph = self.contact[i].glyph_wait <= 0.0;
        if glyph {
            self.contact[i].glyph_wait = 0.13;
        }
        let mut d = self.dice;
        for j in 0..3 {
            let arrow = glyph && j == 0;
            self.add(Particle {
                look: if arrow { Look::Glyph } else { Look::Haze },
                at: at + vec2(side * d.range(46.0, 77.0), d.range(-24.0, 6.0)),
                velocity: vec2(side * d.range(180.0, 370.0), d.range(-480.0, -210.0)),
                drag: 2.4,
                size: if arrow { d.range(24.0, 32.0) } else { d.range(16.0, 37.0) },
                angle: d.range(-0.4, 0.4),
                spin: d.range(-1.5, 1.5),
                age: 0.0,
                life: d.range(0.28, 0.48),
                color,
            });
        }
        self.dice = d;
    }

    /// Call every frame with the speed of the platter, or nothing without a strip or after a mistake.
    pub fn rub(&mut self, side: f32, speed: Option<f32>, dt: f32) {
        let h = &mut self.heat[usize::from(side > 0.0)];
        // The first symbol is used up right when the strip arrives.
        if speed.is_some() && h.level < 0.02 {
            h.flare = h.flare.max(0.75);
        }
        let target = speed.map_or(0.0, |v| 1.0 - 0.5 * (-1.5 * v.abs()).exp());
        let ease = if target > h.level { 0.010 } else { 0.10 };
        h.level += (target - h.level) * (1.0 - (-dt / ease).exp());
        if target == 0.0 && h.level < 0.004 {
            h.level = 0.0;
        }
        h.turned += speed.unwrap_or(0.0) * dt;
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

    /// Flames over the near end of a scratch strip. They hide the symbols and the strip where they are used up.
    pub fn draw_heat(&self, c: &mut Canvas, radius: f32, side: f32, color: Color) {
        let h = &self.heat[usize::from(side > 0.0)];
        let power = h.level.max(h.flare);
        if power <= 0.0 {
            return;
        }
        let (warm, hot) = (color.mix(Color::WHITE, 0.22), color.mix(Color::WHITE, 0.55));
        // From -1 to 1, different for every flame.
        let flicker = |i: f32| (h.turned * 27.0 + i * 2.4).sin() * (h.turned * 16.0 - i * 1.1).cos();
        on_record(c, radius, PLAY_ANGLE, 0.016, |c| {
            let tall = 95.0 + 140.0 * h.level + 45.0 * h.flare;
            c.light(vec2(0.0, -34.0), 150.0 + 60.0 * power + 18.0 * flicker(0.0), color.fade(0.34 * power));
            c.rect(
                Rect::new(-60.0, -tall, 120.0, tall + 14.0),
                20.0,
                Paint::vertical(color.fade(0.0), color.fade(0.38 * power)).soft(12.0).additive(),
            );
            // Not additive, so the symbol that just scored is gone behind it.
            let cover = h.flare.powf(0.6).max(0.45 * h.level);
            c.rect(
                Rect::new(-52.0, -98.0, 104.0, 104.0),
                30.0,
                Paint::vertical(color.scale(0.8).fade(0.55 * cover), warm.fade(0.9 * cover)).soft(24.0),
            );
            for i in 0..9 {
                let x = (i as f32 - 4.0) * 12.0;
                let reach = tall * (0.66 + 0.5 * flicker(i as f32)) * (1.0 - 0.005 * x.abs());
                let paint = Paint::horizontal(hot.fade(0.58 * power), color.fade(0.0)).soft(4.0).additive();
                c.line(vec2(x, 2.0), vec2(x * 1.08, -reach), 9.0, paint);
            }
            // A white core on top, as light alone cannot hide white symbols on a chrome tile. It swells with the hand
            // and with every stroke, and leaves the next symbol readable.
            let core = (0.30 + 0.62 * h.level).min(4.0 * h.level).max(h.flare.sqrt());
            let top = 30.0 + 26.0 * h.level + 20.0 * h.flare + 6.0 * flicker(4.0);
            let glow = |c: &mut Canvas, half: f32, top: f32, soft: f32, k: f32| {
                let place = Rect::new(-half, -top, 2.0 * half, top + 12.0);
                c.rect(place, half, Paint::from(Color::WHITE.fade(k * core)).soft(soft));
            };
            glow(c, 38.0, top + 8.0, 34.0, 0.80);
            glow(c, 25.0, top - 10.0, 18.0, 0.90);
        });
    }

    /// Project onto the top of the scratch tile, following the moving knob
    /// through bends. The short reflection survives the last arrow clearing.
    pub fn draw_contact(&self, c: &mut Canvas, radius: f32, side: f32, color: Color) {
        let s = &self.contact[usize::from(side > 0.0)];
        let k = s.intensity;
        if k <= 0.0 {
            return;
        }
        on_record(c, radius, PLAY_ANGLE, 0.016, |c| {
            let t = if s.dir == Some(ScratchDir::Up) { s.travel } else { 1.0 - s.travel };
            let y = -20.0 - 60.0 * t;
            c.rect(
                Rect::new(-51.0, -143.0, 102.0, 141.0),
                15.0,
                Paint::vertical(color.fade(0.0), color.fade(k * 0.46)).soft(6.0).additive(),
            );
            c.light(vec2(0.0, y), 72.0, color.fade(0.56 * k));
            let hot = color.mix(Color::WHITE, 0.82);
            c.line(
                vec2(-49.0, y),
                vec2(49.0, y),
                4.0,
                Paint::from(hot.fade(0.74 * k)).glow(11.0, color.fade(0.7 * k)).additive(),
            );
        });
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
                Look::Streak => {
                    // The glowing tip separates from the trailing light at speed
                    // and contracts into an ember as the spark slows.
                    let tail = p.at - p.velocity * (0.044 * k);
                    let hot = p.color.mix(Color::WHITE, 0.82);
                    let paint = Paint::horizontal(p.color.fade(0.0), hot.fade(0.93 * fade))
                        .glow(3.4, p.color.fade(0.26 * k))
                        .additive();
                    c.line(tail, p.at, p.size * (0.4 + 0.6 * k), paint);
                    c.light(p.at, p.size * 2.7, p.color.fade(0.54 * fade));
                }
                Look::Dot => {
                    c.light(p.at, p.size * 2.6, p.color.fade(0.8 * fade));
                    c.circle(
                        p.at,
                        p.size * (0.55 + 0.45 * k),
                        Paint::from(p.color.mix(Color::WHITE, 0.45).fade(fade)).soft(1.2),
                    );
                }
                Look::Haze => c.light(p.at, p.size * (1.5 - 0.5 * k), p.color.fade(0.23 * k)),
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

/// Positive screen Y points toward the player. Keep even downstrokes
/// mostly horizontal so the sparks have room before the bottom of the screen.
fn fan(side: f32, dir: ScratchDir, spread: f32) -> Vec2 {
    let angle = spread
        + match dir {
            ScratchDir::Up => -0.56,
            ScratchDir::Down => 0.35,
            ScratchDir::Any => 0.0,
        };
    vec2(side * angle.cos(), angle.sin())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_throws_light_outward_and_tracks_the_platter() {
        for side in [-1.0, 1.0] {
            for dir in [ScratchDir::Up, ScratchDir::Down] {
                let mut fx = Effects::default();
                fx.stroke(Vec2::ZERO, 5.0, side, dir, Color::WHITE);
                assert_eq!((fx.flashes.len(), fx.waves.len()), (1, 1));
                assert!(fx.bolts.iter().all(|b| (b.to.x - b.from.x) * side > 0.0));
                let mut y = 0.0;
                for p in fx.particles.iter().filter(|p| matches!(p.look, Look::Streak)) {
                    assert!(p.velocity.x * side > 0.0);
                    y += p.velocity.y;
                }
                assert!(if dir == ScratchDir::Up { y < 0.0 } else { y > 0.0 });
                fx.update(0.18);
                assert!(fx.flashes.is_empty() && fx.bolts.is_empty());
                assert!(!fx.particles.is_empty(), "sparks outlast the flash");
                fx.update(1.0);
                assert!(fx.waves.is_empty() && fx.particles.is_empty());
            }
        }
    }

    #[test]
    fn the_glow_follows_the_speed_of_the_hand_on_its_own_side() {
        let mut fx = Effects::default();
        let run = |fx: &mut Effects, speed: Option<f32>| {
            for _ in 0..30 {
                fx.update(0.01);
                fx.rub(1.0, speed, 0.01);
            }
            fx.heat[1].level
        };
        let (still, slow, fast) = (run(&mut fx, Some(0.0)), run(&mut fx, Some(0.45)), run(&mut fx, Some(-2.0)));
        assert!(0.4 < still && still + 0.1 < slow && slow + 0.1 < fast && fast < 1.0, "{still} {slow} {fast}");
        assert!(fx.heat[1].turned < 0.0, "the flames go back with the hand");
        run(&mut fx, None);
        assert!(run(&mut fx, None) == 0.0 && fx.heat[0].level == 0.0);
    }

    #[test]
    fn reversing_mid_step_immediately_relights_the_face_and_redirects_the_sparks() {
        let mut fx = Effects::default();
        let radius = 5.0;
        fx.spray(radius, 1.0, ScratchDir::Up, Color::WHITE);
        fx.update(0.01);
        let before = fx.particles.len();
        fx.spray(radius, 1.0, ScratchDir::Down, Color::WHITE);
        assert_eq!(fx.contact[1].intensity, 1.0);
        assert_eq!(fx.contact[1].travel, 0.0);
        let mut count = 0;
        for p in fx.particles[before..].iter().filter(|p| matches!(p.look, Look::Dot)) {
            let (r, angle) = camera::unproject(p.at).unwrap();
            assert!((r - radius).abs() < 0.066 && angle > PLAY_ANGLE);
            assert!(p.velocity.y > 0.0);
            count += 1;
        }
        assert!(count > 0);
        for _ in 0..20 {
            fx.update(0.016);
            fx.spray(radius, 1.0, ScratchDir::Down, Color::WHITE);
        }
        assert_eq!(fx.contact[1].intensity, 0.55);
        fx.update(0.10);
        assert_eq!(fx.contact[1].intensity, 0.0);
    }

    #[test]
    fn scratch_spray_is_visible_and_rate_limited_per_side() {
        let mut fx = Effects::default();
        fx.stroke(Vec2::ZERO, 5.0, 1.0, ScratchDir::Up, Color::WHITE);
        let arrows = |fx: &Effects| fx.particles.iter().filter(|p| matches!(p.look, Look::Glyph)).count();
        assert!(fx.particles.iter().any(|p| matches!(p.look, Look::Haze)));
        let count = fx.particles.len();
        assert_eq!(arrows(&fx), 1);
        fx.spray(5.0, 1.0, ScratchDir::Up, Color::WHITE);
        assert_eq!(fx.particles.len(), count);
        fx.spray(5.0, -1.0, ScratchDir::Down, Color::WHITE);
        assert_eq!(arrows(&fx), 2);
        fx.update(0.06);
        fx.spray(5.0, 1.0, ScratchDir::Up, Color::WHITE);
        assert_eq!(arrows(&fx), 2, "glyphs are less frequent than sparks");
        fx.update(0.08);
        fx.spray(5.0, 1.0, ScratchDir::Down, Color::WHITE);
        assert_eq!(arrows(&fx), 3);
        fx.update(1.0);
        assert!(fx.particles.is_empty());
    }
}
