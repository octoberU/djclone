//! Turns platter readings into the movement of a hand.
//!
//! The platter reports small whole numbers. Turned slowly it alternates between 0 and 1, and a deck at rest can show
//! a single 1 as well. So the slowest readings only count once they go on.

/// Seconds over which readings are averaged: while they only flicker between neighboring numbers, and in a stroke.
const STEADY: f64 = 0.028;
const QUICK: f64 = 0.009;
/// Travel at the slowest reading before it counts as turning, in raw units times seconds, and how long it is
/// remembered.
const NUDGE: f64 = 0.014;
const NUDGE_MEMORY: f64 = 0.10;
/// A spin back: travel beyond the speed of a slow drag.
const DRAG: f64 = 2.5;
const SPIN: f64 = 0.45;

#[derive(Clone, Debug, Default)]
pub struct Hand {
    raw: i32,
    time: f64,
    speed: f64,
    nudge: f64,
    spin: f64,
    spent: bool,
    /// When it last turned.
    turned: f64,
}

impl Hand {
    /// A reading of the platter. Returns the speed that counts, which is 0 for jitter.
    pub fn read(&mut self, raw: i32, time: f64) -> i32 {
        self.advance(time);
        self.raw = raw;
        if raw >= 0 {
            (self.spin, self.spent) = (0.0, false);
        }
        let counts = raw.abs() > 1 || (raw != 0 && self.nudge * raw as f64 >= NUDGE);
        if !counts {
            return 0;
        }
        // The filter integrated the previous reading up to this instant.
        // Give the audio mixer the new direction on the very first frame
        // of a definite stroke, while still smoothing slow nudges.
        if raw.abs() > 1 && (self.speed.abs() < 0.1 || self.speed * (raw as f64) < 0.0) {
            self.speed = raw as f64 * 0.5;
        }
        self.turned = time;
        raw
    }

    /// Averaged speed in raw units.
    pub fn speed(&mut self, time: f64) -> f32 {
        self.advance(time);
        self.speed as f32
    }

    /// Seconds since it last turned.
    pub fn rested(&self, time: f64) -> f64 {
        time - self.turned
    }

    /// Whether the platter was just thrown back. True once for each spin.
    pub fn threw_back(&mut self) -> bool {
        let thrown = self.spin >= SPIN && !self.spent;
        self.spent |= thrown;
        thrown
    }

    /// The current movement backwards belongs to a scratch, so it is no spin.
    pub fn scratched(&mut self) {
        self.spin = 0.0;
        self.spent = self.raw < 0;
    }

    fn advance(&mut self, time: f64) {
        // After a break the last reading says nothing about the time in between.
        let dt = (time - self.time).clamp(0.0, 0.05);
        self.time = self.time.max(time);
        let raw = self.raw as f64;
        let smooth = if (raw - self.speed).abs() > 1.6 { QUICK } else { STEADY };
        self.speed = raw + (self.speed - raw) * (-dt / smooth).exp();
        self.nudge = self.nudge * (-dt / NUDGE_MEMORY).exp() + raw.clamp(-1.0, 1.0) * dt;
        self.spin = (self.spin + (-raw - DRAG) * dt).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Readings 10 ms apart, as from a PS3 deck, repeated every 4 ms as the decoder does. Returns what counts, the
    /// speed at the end and the time of a spin back.
    fn turn(readings: &[i32]) -> (Vec<i32>, f32, Option<f64>) {
        let (mut hand, mut counted, mut thrown) = (Hand::default(), vec![], None);
        for (i, &raw) in readings.iter().enumerate() {
            let t = 1.0 + i as f64 * 0.01;
            for t in [t, t + 0.004, t + 0.008].into_iter().take(if raw == 0 { 1 } else { 3 }) {
                counted.push(hand.read(raw, t));
                if hand.threw_back() {
                    thrown.get_or_insert(t - 1.0);
                }
            }
        }
        let speed = hand.speed(1.0 + readings.len() as f64 * 0.01);
        (counted, speed, thrown)
    }

    #[test]
    fn a_firm_stroke_is_audible_on_the_first_report_in_each_direction() {
        let mut hand = Hand::default();
        hand.read(4, 1.0);
        assert!(hand.speed(1.0) > 0.0);
        hand.read(-3, 1.04);
        assert!(hand.speed(1.04) < 0.0);
        hand.read(3, 1.05);
        assert!(hand.speed(1.05) > 0.0);
    }

    #[test]
    fn a_single_flicker_at_rest_is_not_a_movement() {
        let mut rest = [0; 100];
        (rest[10], rest[30], rest[50], rest[75]) = (1, -1, 1, 1);
        let (counted, speed, _) = turn(&rest);
        assert!(counted.iter().all(|&v| v == 0), "{counted:?}");
        assert!(speed.abs() < 0.01);
    }

    #[test]
    fn slow_turning_is_steady_and_in_one_direction() {
        for (slow, mean) in [([1, 0], 0.5), ([0, -2], -1.0), ([-1, 0], -0.5), ([1, 1], 1.0)] {
            let (counted, _, thrown) = turn(&slow.repeat(50));
            let started = counted.iter().position(|&v| v != 0).unwrap();
            assert!(started <= 8, "{slow:?} counts from reading {started}");
            assert!(counted.iter().all(|&v| v == 0 || (v > 0) == (mean > 0.0)));
            assert_eq!(thrown, None, "a drag is not a spin");
            // The gaps between readings do not stop the record.
            let mut hand = Hand::default();
            for i in 0..200 {
                hand.read(slow[i % 2], i as f64 * 0.01);
                let speed = hand.speed(i as f64 * 0.01 + 0.005);
                assert!(i < 20 || (speed / mean - 1.0).abs() < 0.5, "{slow:?}: {speed}");
            }
        }
    }

    #[test]
    fn it_stops_when_the_platter_stops() {
        let mut readings = vec![4; 20];
        assert!((turn(&readings).1 - 4.0).abs() < 0.01);
        readings.extend([0; 10]);
        assert!(turn(&readings).1 < 0.1);
    }

    #[test]
    fn a_fast_throw_back_is_a_spin_and_a_scratch_is_not() {
        // The speed of a real deck flickers between neighboring readings.
        let spin = turn(&[-2, -4, -6, -4, -6, -8, -6, -4, -6, -6, -4, -6, -4, -6, -4, -6, -4, -6]).2.unwrap();
        assert!((0.10..0.18).contains(&spin), "{spin}");
        assert!(turn(&[-3; 60]).2.is_none(), "too slow");
        // The strokes of the recorded traces.
        let stroke = [0, -2, -4, -6, -8, -6, -4, 0, 1, 3, 7, 3, 1, 0];
        assert!(turn(&stroke.repeat(6)).2.is_none());
        // Going on after a scratch counts only once the hand has stopped.
        let mut hand = Hand::default();
        let mut pull = |from: usize, raw: i32| {
            (from..from + 30).any(|i| {
                hand.read(raw, i as f64 * 0.01);
                if i == 5 {
                    hand.scratched();
                }
                hand.threw_back()
            })
        };
        assert!(!pull(0, -6));
        assert!(!pull(30, 0));
        assert!(pull(60, -6));
        assert!(!pull(90, -6), "once for each spin");
    }

    #[test]
    fn the_recorded_deck_never_loses_a_stroke() {
        let csv = include_str!("../tests/data/santroller-replay.csv");
        let (mut hand, mut strokes, mut kept) = (Hand::default(), 0, 0);
        for (i, line) in csv.lines().skip(1).filter(|l| l.starts_with("xcheck")).enumerate() {
            let raw: i32 = line.split(',').nth(5).unwrap().parse().unwrap();
            strokes += (raw.abs() > 1) as u32;
            kept += (raw.abs() > 1 && hand.read(raw, i as f64 * 0.008) == raw) as u32;
        }
        assert!(strokes > 100);
        assert_eq!(strokes, kept);
    }
}
