//! A cable that hangs between two places and swings.

use djc_ui::{Canvas, Paint, ShapeKind, Vec2, vec2};

const POINTS: usize = 15;
const STEP: f32 = 1.0 / 240.0;
const GRAVITY: f32 = 2600.0;
/// Speed that is left after a step.
const DRAG: f32 = 0.988;

pub struct Rope {
    /// Where each point is, and was one step ago.
    points: Vec<(Vec2, Vec2)>,
    pub length: f32,
    due: f32,
}

impl Rope {
    pub fn new(from: Vec2, length: f32) -> Self {
        let place = |i| from + vec2(0.0, length * i as f32 / (POINTS - 1) as f32);
        Self { points: (0..POINTS).map(|i| (place(i), place(i))).collect(), length, due: 0.0 }
    }

    pub fn end(&self) -> Vec2 {
        self.points[POINTS - 1].0
    }

    /// Where the cable goes at its end.
    pub fn heading(&self) -> Vec2 {
        (self.end() - self.points[POINTS - 3].0).normalize_or(Vec2::Y)
    }

    /// Throws the end of it.
    pub fn kick(&mut self, speed: Vec2) {
        for (i, p) in self.points.iter_mut().enumerate() {
            p.1 -= speed * STEP * i as f32 / (POINTS - 1) as f32;
        }
    }

    /// `to`: where its end is held, if it is.
    pub fn tick(&mut self, from: Vec2, to: Option<Vec2>, dt: f32) {
        self.due += dt.min(0.05);
        while self.due >= STEP {
            self.due -= STEP;
            for (at, was) in &mut self.points {
                let next = *at + (*at - *was) * DRAG + vec2(0.0, GRAVITY * STEP * STEP);
                (*was, *at) = (*at, next);
            }
            let part = self.length / (POINTS - 1) as f32;
            for _ in 0..14 {
                self.points[0].0 = from;
                // It is stiff where it leaves the jack.
                self.points[1].0 = from + vec2(0.0, part);
                if let Some(to) = to {
                    self.points[POINTS - 1].0 = to;
                    self.points[POINTS - 2].0 = self.points[POINTS - 2].0.lerp(to - vec2(0.0, part), 0.5);
                }
                for i in 1..POINTS {
                    let (a, b) = (self.points[i - 1].0, self.points[i].0);
                    let apart = b - a;
                    let far = apart.length().max(1e-3);
                    let fix = apart * (0.5 * (far - part) / far);
                    self.points[i - 1].0 += fix;
                    self.points[i].0 -= fix;
                }
            }
            self.points[0].0 = from;
            if let Some(to) = to {
                self.points[POINTS - 1].0 = to;
            }
        }
    }

    pub fn curve(&self) -> Curve {
        const PARTS: usize = 4;
        let p = |i: isize| self.points[i.clamp(0, POINTS as isize - 1) as usize].0;
        let mut points: Vec<(Vec2, f32)> = vec![(p(0), 0.0)];
        for i in 0..POINTS as isize - 1 {
            let (a, b, c, d) = (p(i - 1), p(i), p(i + 1), p(i + 2));
            for k in 1..=PARTS {
                let t = k as f32 / PARTS as f32;
                // Catmull and Rom.
                let at = 0.5
                    * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t);
                let (last, far) = points[points.len() - 1];
                points.push((at, far + at.distance(last)));
            }
        }
        Curve(points)
    }
}

/// Points along a cable, and how far along it they are.
pub struct Curve(Vec<(Vec2, f32)>);

impl Curve {
    pub fn length(&self) -> f32 {
        self.0[self.0.len() - 1].1
    }

    /// Draws the part between two lengths.
    pub fn draw(&self, c: &mut Canvas, part: (f32, f32), width: f32, offset: Vec2, paint: impl Into<Paint>) {
        let paint = paint.into();
        let (from, to) = (part.0.max(0.0), part.1.min(self.length()));
        if to - from < 1.0 {
            return;
        }
        let mut line: Vec<(Vec2, f32)> = vec![(self.at(from), from)];
        line.extend(self.0.iter().filter(|p| from < p.1 && p.1 < to));
        line.push((self.at(to), to));
        let half = vec2((to - from) / 2.0, width / 2.0);
        // Room for a smooth or a blurred edge.
        let wide = half.y + 1.5 + paint.soft.max(paint.glow.0);
        let rows: Vec<_> = (0..line.len())
            .map(|i| {
                let (a, b) = (line[i.saturating_sub(1)].0, line[(i + 1).min(line.len() - 1)].0);
                let side = (b - a).normalize_or(Vec2::Y).perp() * wide;
                let (at, x) = (line[i].0 + offset, line[i].1 - from - half.x);
                ([((at - side).extend(1.0), vec2(x, -wide)), ((at + side).extend(1.0), vec2(x, wide))], 1.0)
            })
            .collect();
        c.strip(ShapeKind::Rect, half, half.y.min(half.x), [0.0; 4], &paint, rows);
    }

    fn at(&self, far: f32) -> Vec2 {
        let i = self.0.partition_point(|p| p.1 < far).clamp(1, self.0.len() - 1);
        let ((a, x), (b, y)) = (self.0[i - 1], self.0[i]);
        a.lerp(b, ((far - x) / (y - x).max(1e-3)).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_hangs_between_its_ends_and_comes_to_rest() {
        let (from, to) = (vec2(100.0, 0.0), vec2(500.0, 300.0));
        let mut rope = Rope::new(from, 560.0);
        (0..600).for_each(|_| rope.tick(from, Some(to), 1.0 / 120.0));
        let curve = rope.curve();
        assert!((curve.length() - 560.0).abs() < 25.0, "{}", curve.length());
        assert_eq!((curve.0[0].0, rope.end()), (from, to));
        let before = curve.at(280.0);
        rope.tick(from, Some(to), 1.0 / 120.0);
        assert!(rope.curve().at(280.0).distance(before) < 0.5);
        // Let go, it hangs straight down.
        (0..2400).for_each(|_| rope.tick(from, None, 1.0 / 120.0));
        assert!((rope.end().x - from.x).abs() < 8.0 && rope.end().y > 520.0, "{}", rope.end());
    }
}
