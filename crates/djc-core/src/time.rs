//! Ticks and their mapping to seconds.

use serde::{Deserialize, Serialize};

/// Ticks per quarter note.
pub const PPQ: i32 = 480;
pub type Tick = i32;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoChange {
    pub tick: Tick,
    pub bpm: f64,
}

/// Tempo changes in steps. `offset` is the position of tick 0 in the audio, in seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoMap {
    #[serde(default)]
    pub offset: f64,
    pub changes: Vec<TempoChange>,
}

impl TempoMap {
    pub fn constant(bpm: f64, offset: f64) -> Self {
        Self { offset, changes: vec![TempoChange { tick: 0, bpm }] }
    }

    pub fn validate(&self) -> Result<(), String> {
        match self.changes.first() {
            None => return Err("tempo map is empty".into()),
            Some(c) if c.tick != 0 => return Err("first tempo change must be at tick 0".into()),
            _ => {}
        }
        if self.changes.iter().any(|c| !(c.bpm.is_finite() && (20.0..=400.0).contains(&c.bpm))) {
            return Err("tempo must be between 20 and 400 BPM".into());
        }
        if self.changes.windows(2).any(|w| w[1].tick <= w[0].tick) {
            return Err("tempo changes must be in increasing tick order".into());
        }
        // Judging starts at time zero, so it takes time in proportion.
        if !(-7200.0..=7200.0).contains(&self.offset) {
            return Err("offset must be within two hours".into());
        }
        Ok(())
    }

    pub fn seconds_f(&self, tick: f64) -> f64 {
        let mut t = self.offset;
        for (i, c) in self.changes.iter().enumerate() {
            let per_tick = 60.0 / c.bpm / PPQ as f64;
            match self.changes.get(i + 1) {
                Some(n) if tick > n.tick as f64 => t += (n.tick - c.tick) as f64 * per_tick,
                _ => return t + (tick - c.tick as f64) * per_tick,
            }
        }
        t
    }

    pub fn seconds(&self, tick: Tick) -> f64 {
        self.seconds_f(tick as f64)
    }

    /// The inverse of [`Self::seconds_f`].
    pub fn ticks(&self, seconds: f64) -> f64 {
        let mut t = self.offset;
        for (i, c) in self.changes.iter().enumerate() {
            let per_tick = 60.0 / c.bpm / PPQ as f64;
            if let Some(n) = self.changes.get(i + 1) {
                let end = t + (n.tick - c.tick) as f64 * per_tick;
                if seconds > end {
                    t = end;
                    continue;
                }
            }
            return c.tick as f64 + (seconds - t) / per_tick;
        }
        0.0
    }

    pub fn beat(&self, seconds: f64) -> f64 {
        self.ticks(seconds) / PPQ as f64
    }

    pub fn bpm_at(&self, seconds: f64) -> f64 {
        let t = self.ticks(seconds);
        self.changes.iter().rev().find(|c| c.tick as f64 <= t).or(self.changes.first()).map_or(120.0, |c| c.bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_across_tempo_changes() {
        let m = TempoMap {
            offset: 0.25,
            changes: vec![
                TempoChange { tick: 0, bpm: 120.0 },
                TempoChange { tick: 960, bpm: 90.0 },
                TempoChange { tick: 4800, bpm: 174.0 },
            ],
        };
        m.validate().unwrap();
        assert!((m.seconds(960) - 1.25).abs() < 1e-12);
        for t in (-480..9600).step_by(37) {
            assert!((m.ticks(m.seconds(t)) - t as f64).abs() < 1e-6, "tick {t}");
        }
    }

    #[test]
    fn rejects_bad_maps() {
        assert!(TempoMap { offset: 0.0, changes: vec![] }.validate().is_err());
        assert!(TempoMap::constant(0.0, 0.0).validate().is_err());
        assert!(TempoMap::constant(f64::NAN, 0.0).validate().is_err());
    }
}
