//! Turns the movement of a mouse into readings of a platter.
//!
//! A mouse reports steps, 125 to 8000 times a second, and a platter its speed in small whole numbers. So the steps of
//! the last few milliseconds are added up, and what rounding loses goes into the next reading, as on a real deck, which
//! alternates between 0 and 1 when it is turned slowly.

use std::collections::VecDeque;

/// Steps of the mouse per second that make a speed of 1. A quick stroke of 2 cm at 1000 dpi then has the speed of a
/// stroke on a deck.
const STEPS: f32 = 1200.0;
/// Seconds that are added up: the time between two reports of a slow mouse.
const WINDOW: f64 = 0.008;
/// Seconds between readings at a steady speed.
const REPEAT: f64 = 0.004;
/// Seconds without a report until it stands still.
const REST: f64 = 0.013;
/// The fastest reading.
const MOST: f32 = 16.0;

/// Seconds that a hand is remembered to have rubbed one way.
const MEMORY: f64 = 0.06;
/// Steps that a hand has to go the other way at least.
const DRIFT: f32 = 8.0;

/// Whether the hand rubs sideways or up and down. A stroke is never quite straight and bends where it turns back, so
/// only what goes along with it counts, until the hand clearly goes the other way.
#[derive(Debug, Default)]
pub struct Lean {
    /// How far it went lately, sideways and up or down.
    far: (f32, f32),
    time: f64,
    sideways: bool,
}

impl Lean {
    /// Takes how far the mouse has moved since the last call. Returns whether it goes sideways.
    pub fn sideways(&mut self, time: f64, x: f32, y: f32) -> bool {
        if (x, y) != (0.0, 0.0) {
            let left = (-(time - self.time).max(0.0) / MEMORY).exp() as f32;
            self.far = (self.far.0 * left + x.abs(), self.far.1 * left + y.abs());
            self.time = time;
            let (own, other) = if self.sideways { self.far } else { (self.far.1, self.far.0) };
            self.sideways ^= other > 1.5 * own + DRIFT;
        }
        self.sideways
    }
}

#[derive(Debug, Default)]
pub struct Rub {
    /// Time, seconds since the one before, and travel in units of speed times seconds.
    steps: VecDeque<(f64, f64, f32)>,
    speed: f32,
    carry: f32,
    raw: i32,
    read: f64,
    moved: f64,
}

impl Rub {
    /// Call often, with how far the mouse has moved forward since the last call, in its own steps. Returns the
    /// reading of the platter.
    pub fn turn(&mut self, time: f64, steps: f32) -> i32 {
        if steps != 0.0 {
            // A change of direction counts at once.
            if steps * self.speed < 0.0 {
                self.steps.clear();
                self.carry = 0.0;
            }
            self.steps.push_back((time, (time - self.moved).min(REST), steps / STEPS));
            self.moved = time;
        }
        if time - self.moved > REST {
            *self = Self { read: self.read, moved: self.moved, ..Self::default() };
            return 0;
        }
        while self.steps.front().is_some_and(|s| time - s.0 >= WINDOW) {
            self.steps.pop_front();
        }
        // A report that is a little late is no stop.
        if !self.steps.is_empty() {
            // Two reports of a slow mouse can be closer than usual, but took as long together.
            let (took, travel) = self.steps.iter().fold((0.0, 0.0), |all, s| (all.0 + s.1, all.1 + s.2));
            self.speed = (travel / took.max(WINDOW) as f32).clamp(-MOST, MOST);
        }
        let turned = self.speed.abs() >= 1.5 && self.speed.signum() as i32 != self.raw.signum();
        if turned || time - self.read >= REPEAT - 1e-6 {
            self.carry += self.speed;
            self.raw = self.carry.round() as i32;
            self.carry -= self.raw as f32;
            self.read = time;
        }
        self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Hand;

    /// A mouse with so many reports a second moves at a speed in steps per second. Returns the reading of every
    /// millisecond.
    fn slide(rub: &mut Rub, from: f64, seconds: f64, reports: f64, speed: f64) -> Vec<i32> {
        let (mut sent, mut last) = (0.0, 0.0);
        (0..(seconds * 1000.0) as usize)
            .map(|ms| {
                let t = ms as f64 * 0.001;
                let mut steps = 0.0;
                if ((t + 1e-9) * reports).floor() > last {
                    last = ((t + 1e-9) * reports).floor();
                    let now = (t * speed).trunc();
                    steps = now - std::mem::replace(&mut sent, now);
                }
                rub.turn(from + t, steps as f32)
            })
            .collect()
    }

    #[test]
    fn the_speed_is_the_same_for_every_mouse() {
        for reports in [125.0, 500.0, 1000.0, 8000.0] {
            for speed in [600.0, -2500.0, 7000.0] {
                let raw = slide(&mut Rub::default(), 1.0, 1.0, reports, speed);
                let mean = raw[100..].iter().sum::<i32>() as f64 / (raw.len() - 100) as f64;
                let want = speed / STEPS as f64;
                assert!((mean / want - 1.0).abs() < 0.12, "{reports} Hz at {speed}: {mean}, not {want}");
                let steady = raw[100..].iter().all(|r| (*r as f64 - want).abs() < 2.0);
                assert!(steady, "{reports} Hz at {speed}: {:?}", &raw[100..160]);
            }
        }
    }

    #[test]
    fn turning_back_and_stopping_are_noticed_at_once() {
        for reports in [125.0, 1000.0] {
            let mut rub = Rub::default();
            let there = slide(&mut rub, 1.0, 0.1, reports, 8000.0);
            assert!(there.iter().position(|r| *r > 0).unwrap() <= 9, "{there:?}");
            let back = slide(&mut rub, 1.1, 0.1, reports, -8000.0);
            assert!(back.iter().position(|r| *r < 0).unwrap() <= 9, "{back:?}");
            let rest = slide(&mut rub, 1.2, 0.1, reports, 0.0);
            assert!(rest.iter().rposition(|r| *r != 0).unwrap() <= 14, "{rest:?}");
        }
    }

    #[test]
    fn a_hand_rubs_either_way_and_its_drift_does_not_count() {
        // Strokes of 60 ms along an arc, with a rest at each end.
        let stroke = |lean: &mut Lean, from: f64, across: bool| -> Vec<bool> {
            let mut all = vec![];
            for ms in 0..600 {
                let (t, way) = (ms % 100, if ms / 100 % 2 == 0 { 1.0 } else { -1.0 });
                let along = if t < 60 { 6.0 * way } else { 0.0 };
                let drift = if t < 60 { (t as f32 / 30.0 - 1.0) * 3.0 } else { (t % 20 == 0) as u8 as f32 };
                let (x, y) = if across { (along, drift) } else { (drift, along) };
                all.push(lean.sideways(from + ms as f64 * 0.001, x, y));
            }
            all
        };
        let mut lean = Lean::default();
        assert!(stroke(&mut lean, 1.0, false).iter().all(|s| !s));
        for (from, across) in [(2.0, true), (2.6, false), (3.2, true)] {
            let all = stroke(&mut lean, from, across);
            let late = all.iter().rposition(|s| *s != across).map_or(0, |i| i + 1);
            assert!(late <= 60, "it took {late} ms");
        }
        // After a moment of rest it is noticed at once.
        assert!(stroke(&mut lean, 5.0, false)[8..].iter().all(|s| !s));
    }

    #[test]
    fn a_slow_drag_counts_and_a_nudge_of_the_table_does_not() {
        let (mut rub, mut hand) = (Rub::default(), Hand::default());
        let slow = slide(&mut rub, 1.0, 0.6, 1000.0, 500.0);
        let counted: Vec<i32> = slow.iter().enumerate().map(|(i, r)| hand.read(*r, 1.0 + i as f64 * 0.001)).collect();
        assert!(counted.iter().all(|c| *c >= 0) && counted[200..].iter().any(|c| *c > 0));
        let (mut rub, mut hand) = (Rub::default(), Hand::default());
        for ms in 0..500 {
            let steps = if ms % 100 == 0 { 1.0 } else { 0.0 };
            let t = 1.0 + ms as f64 * 0.001;
            assert_eq!(hand.read(rub.turn(t, steps), t), 0);
        }
    }
}
