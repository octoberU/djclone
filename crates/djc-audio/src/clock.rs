//! Turns device playback positions into a smooth song clock.
//!
//! The device reports which frame was at the speaker at which host time, with some jitter. The mixer's anchors say
//! which song time a frame carries. Together they give the audible song time. As in osu!, the clock itself runs on
//! the host clock: the error against the reports decays with `HALF_LIFE`, and a large one is corrected at once.

use crate::mixer::Anchor;

const ANCHORS: usize = 256;
/// Seconds.
const HALF_LIFE: f64 = 0.050;
/// Seconds. Larger errors are corrected at once.
const SNAP: f64 = 0.030;

/// Written by the audio thread, read by the game thread.
pub(crate) struct Timeline {
    anchors: [Anchor; ANCHORS],
    count: usize,
    /// `(host seconds, device frames played)`
    played: Option<(f64, f64)>,
    rate: f64,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { anchors: [Anchor::default(); ANCHORS], count: 0, played: None, rate: 48_000.0 }
    }
}

impl Timeline {
    pub fn push_anchor(&mut self, a: Anchor) {
        // Skip blocks that just carry on at the same rate.
        if self.count > 0 {
            let last = self.anchors[(self.count - 1) % ANCHORS];
            let expected = last.song + (a.frame.saturating_sub(last.frame)) as f64 / self.rate * last.rate;
            if last.id == a.id && last.rate == a.rate && (expected - a.song).abs() < 1e-7 {
                return;
            }
        }
        self.anchors[self.count % ANCHORS] = a;
        self.count += 1;
    }

    pub fn set_played(&mut self, host: f64, frames: f64, rate: f64) {
        self.played = Some((host, frames));
        self.rate = rate;
    }

    /// `(host, song, rate)` for the newest position report.
    fn audible(&self, id: u32) -> Option<(f64, f64, f64)> {
        let (host, frames) = self.played?;
        let oldest = self.count.saturating_sub(ANCHORS);
        let a = (oldest..self.count).rev().map(|i| self.anchors[i % ANCHORS]).find(|a| a.frame as f64 <= frames)?;
        (a.id == id).then(|| (host, a.song + (frames - a.frame as f64) / self.rate * a.rate, a.rate))
    }
}

#[derive(Clone, Debug, Default)]
pub struct SongClock {
    id: u32,
    start: f64,
    /// The song that follows without a break, and when in this one.
    next: Option<(u32, f64)>,
    /// `(host, song, rate)`
    state: Option<(f64, f64, f64)>,
    jitter: f64,
}

impl SongClock {
    pub(crate) fn reset(&mut self, id: u32, start: f64) {
        *self = Self { id, start, ..Default::default() };
    }

    pub(crate) fn update(&mut self, timeline: &Timeline) {
        // Until the game goes over to the next song too, time runs on in this one.
        let after = || {
            let (id, at) = self.next?;
            timeline.audible(id).map(|(host, song, rate)| (host, song + at, rate))
        };
        let Some((host, song, rate)) = timeline.audible(self.id).or_else(after) else { return };
        self.state = Some(match self.state {
            Some((h, s, r)) if r == rate => {
                if host <= h {
                    return;
                }
                let predicted = s + (host - h) * rate;
                let error = song - predicted;
                self.jitter += (error.abs() - self.jitter) * 0.02;
                if error.abs() > SNAP {
                    (host, song, rate)
                } else {
                    (host, predicted + error * (1.0 - 0.5f64.powf((host - h) / HALF_LIFE)), rate)
                }
            }
            _ => (host, song, rate),
        });
    }

    pub(crate) fn follow(&mut self, id: u32, at: f64) {
        self.next = Some((id, at));
    }

    /// From now on this is the clock of the next song. Returns its number.
    pub(crate) fn turn_over(&mut self) -> Option<u32> {
        let (id, at) = self.next.take()?;
        (self.id, self.start) = (id, self.start - at);
        if let Some(state) = &mut self.state {
            state.1 -= at;
        }
        Some(id)
    }

    /// Song time at the speakers at a host time. Until playback gets there, the start time.
    pub fn at(&self, host: f64) -> f64 {
        self.state.map_or(self.start, |(h, s, r)| s + (host - h) * r)
    }

    /// 1 while playing, 0 while paused, negative while spinning back.
    pub fn rate(&self) -> f64 {
        self.state.map_or(0.0, |s| s.2)
    }

    pub fn running(&self) -> bool {
        self.state.is_some()
    }

    /// Average error of the device reports against the clock, in seconds.
    pub fn jitter(&self) -> f64 {
        self.jitter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(frame: u64, song: f64, rate: f64) -> Anchor {
        Anchor { frame, song, rate, id: 1 }
    }

    /// Plays `seconds` of 10 ms reports with alternating jitter; returns the worst clock error.
    fn play(
        clock: &mut SongClock,
        t: &mut Timeline,
        from: f64,
        seconds: f64,
        jitter: f64,
        truth: impl Fn(f64) -> f64,
    ) -> f64 {
        let mut worst = 0f64;
        for i in 0..(seconds * 100.0) as usize {
            let host = from + i as f64 * 0.01;
            let noise = if i % 2 == 0 { jitter } else { -jitter };
            t.set_played(host, (host + noise) * 48_000.0, 48_000.0);
            clock.update(t);
            if i > 20 {
                worst = worst.max((clock.at(host + 0.004) - truth(host + 0.004)).abs());
            }
        }
        worst
    }

    #[test]
    fn smooths_jitter() {
        let (mut c, mut t) = (SongClock::default(), Timeline::default());
        c.reset(1, -2.0);
        assert_eq!(c.at(123.0), -2.0);
        t.push_anchor(anchor(0, -2.0, 1.0));
        let worst = play(&mut c, &mut t, 0.0, 5.0, 0.002, |h| h - 2.0);
        assert!(worst < 0.0008, "{worst}");
    }

    #[test]
    fn follows_pauses_and_spinback_at_the_audible_moment() {
        let (mut c, mut t) = (SongClock::default(), Timeline::default());
        c.reset(1, 0.0);
        t.push_anchor(anchor(0, 0.0, 1.0));
        play(&mut c, &mut t, 0.0, 1.0, 0.0, |h| h);
        // Mixed already, but not audible until frame 72,000.
        t.push_anchor(anchor(72_000, 1.5, -4.0));
        t.set_played(1.4, 1.4 * 48_000.0, 48_000.0);
        c.update(&t);
        assert_eq!(c.rate(), 1.0);
        t.set_played(1.6, 1.6 * 48_000.0, 48_000.0);
        c.update(&t);
        assert_eq!(c.rate(), -4.0);
        assert!((c.at(1.6) - 1.1).abs() < 1e-9);
    }

    #[test]
    fn ignores_the_previous_song() {
        let (mut c, mut t) = (SongClock::default(), Timeline::default());
        t.push_anchor(anchor(0, 50.0, 1.0));
        t.set_played(1.0, 48_000.0, 48_000.0);
        c.reset(2, -3.0);
        c.update(&t);
        assert_eq!(c.at(9.0), -3.0);
        assert!(!c.running());
    }

    #[test]
    fn time_runs_on_into_the_next_song() {
        let (mut c, mut t) = (SongClock::default(), Timeline::default());
        c.reset(1, 0.0);
        c.follow(2, 3.0);
        t.push_anchor(anchor(0, 0.0, 1.0));
        t.push_anchor(Anchor { id: 2, ..anchor(141_600, -0.05, 1.0) });
        assert!(play(&mut c, &mut t, 0.0, 3.5, 0.001, |h| h) < 0.001);
        assert_eq!(c.turn_over(), Some(2));
        assert!((c.at(3.6) - 0.6).abs() < 0.001);
        assert!(play(&mut c, &mut t, 3.5, 1.0, 0.001, |h| h - 3.0) < 0.001);
        assert_eq!(c.turn_over(), None);
    }

    #[test]
    fn steady_playback_never_overflows_the_ring() {
        let mut t = Timeline::default();
        for i in 0..100_000u64 {
            t.push_anchor(anchor(i * 480, i as f64 * 0.01, 1.0));
        }
        assert!(t.count < ANCHORS, "{}", t.count);
    }
}
