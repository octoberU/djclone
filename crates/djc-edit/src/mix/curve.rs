//! Automation curves.

use djc_core::Tick;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub at: Tick,
    pub value: f32,
}

/// Linear between points, constant before the first and after the last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Curve(pub Vec<Point>);

impl Curve {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `None` if the curve has no points.
    pub fn value(&self, at: Tick) -> Option<f32> {
        let next = self.0.partition_point(|p| p.at <= at);
        let Some(a) = next.checked_sub(1).map(|i| self.0[i]) else { return self.0.first().map(|p| p.value) };
        let Some(b) = self.0.get(next) else { return Some(a.value) };
        Some(a.value + (b.value - a.value) * (at - a.at) as f32 / (b.at - a.at) as f32)
    }

    /// Adds a point, or changes the one at this tick.
    pub fn set(&mut self, at: Tick, value: f32) {
        match self.0.binary_search_by_key(&at, |p| p.at) {
            Ok(i) => self.0[i].value = value,
            Err(i) => self.0.insert(i, Point { at, value }),
        }
    }

    pub(super) fn tidy(&mut self, low: f32, high: f32) {
        self.0.retain(|p| p.value.is_finite());
        self.0.iter_mut().for_each(|p| p.value = p.value.clamp(low, high));
        self.0.sort_by_key(|p| p.at);
        self.0.dedup_by_key(|p| p.at);
    }

    pub(super) fn scale(&mut self, k: f64) {
        self.0.iter_mut().for_each(|p| p.at = (p.at as f64 * k).round() as Tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_between_points() {
        let mut c = Curve::default();
        assert_eq!(c.value(5), None);
        c.set(100, 1.0);
        c.set(0, 0.0);
        c.set(200, 0.5);
        assert_eq!([-10, 0, 50, 100, 150, 900].map(|t| c.value(t).unwrap()), [0.0, 0.0, 0.5, 1.0, 0.75, 0.5]);
        c.set(100, 0.2);
        assert_eq!((c.0.len(), c.value(100)), (3, Some(0.2)));
        c.0.push(Point { at: 0, value: f32::NAN });
        c.0.push(Point { at: 50, value: 9.0 });
        c.tidy(0.0, 2.0);
        assert_eq!(
            c.0.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
            [(0, 0.0), (50, 2.0), (100, 0.2), (200, 0.5)]
        );
    }
}
