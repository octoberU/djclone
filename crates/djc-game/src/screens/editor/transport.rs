//! Playhead of the editor: play, pause, seek and step by the beat grid.

use crate::app::Cx;
use djc_audio::Music;
use djc_core::{PPQ, TempoMap};
use djc_platform::host_time;
use std::sync::Arc;

/// Snap divisions per beat.
pub const SNAPS: [(i32, &str); 8] =
    [(1, "1/1"), (2, "1/2"), (3, "1/3"), (4, "1/4"), (6, "1/6"), (8, "1/8"), (12, "1/12"), (16, "1/16")];

pub struct Transport {
    /// Song time shown on screen, seconds.
    at: f64,
    playing: bool,
    pub music: Option<Arc<Music>>,
    pub length: f64,
    /// Jumps from the second time to the first. If that is later, it skips what is in between.
    around: Option<(f64, f64)>,
    /// Index into [`SNAPS`].
    pub snap: usize,
    gains: [f32; 4],
    /// The tempo `at` was last used with, to keep it on the same beat when the tempo changes.
    tempo: TempoMap,
}

impl Transport {
    pub fn new(tempo: TempoMap, length: f64) -> Self {
        Self { at: 0.0, playing: false, music: None, length, around: None, snap: 3, gains: [1.0; 4], tempo }
    }

    pub fn at(&self) -> f64 {
        self.at
    }
    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn toggle(&mut self, cx: &mut Cx) {
        if self.playing { self.pause(cx) } else { self.play(cx) }
    }

    pub fn play(&mut self, cx: &mut Cx) {
        let Some(music) = &self.music else { return };
        if self.at >= self.length - 0.05 {
            self.at = 0.0;
        }
        // The clock counts what leaves the speakers, the player hears it one offset later.
        cx.audio.play(music.clone(), self.at + cx.settings.audio_offset as f64 / 1000.0, 0.004);
        cx.audio.stem_gains(self.gains);
        self.playing = true;
    }

    pub fn pause(&mut self, cx: &mut Cx) {
        if self.playing {
            cx.audio.stop(0.02);
            self.playing = false;
        }
    }

    pub fn seek(&mut self, cx: &mut Cx, to: f64) {
        self.at = to.clamp(0.0, self.length);
        if self.playing {
            self.play(cx);
        }
    }

    pub fn around(&self) -> Option<(f64, f64)> {
        self.around
    }

    /// Starts, moves or ends a loop without a gap.
    pub fn go_around(&mut self, cx: &mut Cx, around: Option<(f64, f64)>) {
        if self.around == around {
            return;
        }
        self.around = around;
        if let Some(m) = &mut self.music {
            *m = Arc::new(Music { around, ..(**m).clone() });
            if self.playing {
                cx.audio.swap(m.clone());
            }
        }
    }

    pub fn step(&mut self, cx: &mut Cx, tempo: &TempoMap, steps: i32) {
        let to = step(tempo, self.at, SNAPS[self.snap].0, steps);
        self.seek(cx, to);
    }

    /// Song volume. The samples are shared, so replacing the music is cheap.
    pub fn set_gain(&mut self, cx: &mut Cx, gain: f32) {
        if let Some(m) = &mut self.music {
            *m = Arc::new(Music { gain, ..(**m).clone() });
            if self.playing {
                cx.audio.swap(m.clone());
            }
        }
    }

    /// Swaps in a changed version of the song and keeps playing.
    pub fn replace(&mut self, cx: &mut Cx, music: Arc<Music>, tempo: &TempoMap, length: f64) {
        self.music = Some(music.clone());
        if !self.reshape(cx, tempo, length) && self.playing {
            cx.audio.swap(music);
        }
    }

    /// New tempo or length. The playhead stays on its beat. Returns whether the tempo changed, which seeks.
    pub fn reshape(&mut self, cx: &mut Cx, tempo: &TempoMap, length: f64) -> bool {
        self.length = length;
        let old = std::mem::replace(&mut self.tempo, tempo.clone());
        let moved = old != *tempo;
        if moved || self.at > length {
            self.seek(cx, tempo.seconds_f(old.ticks(self.at)));
        }
        moved
    }

    /// Only sent on change.
    pub fn gains(&mut self, cx: &mut Cx, gains: [f32; 4]) {
        if self.gains != gains {
            self.gains = gains;
            if self.playing {
                cx.audio.stem_gains(gains);
            }
        }
    }

    pub fn update(&mut self, cx: &mut Cx) {
        if !self.playing {
            return;
        }
        let offset = (cx.settings.video_offset - cx.settings.audio_offset) as f64 / 1000.0;
        // What will be heard when this frame is shown.
        let heard = cx.audio.clock().at(host_time() + cx.frame_time.min(0.03) as f64) + offset;
        self.at = follow(self.at, heard, self.around);
        if self.at >= self.length {
            self.at = self.length;
            self.pause(cx);
        }
    }
}

/// Where the playhead is once `heard` is played. Never backwards, because the clock still settles a little after a start,
/// except where a loop starts again.
fn follow(at: f64, heard: f64, around: Option<(f64, f64)>) -> f64 {
    let Some((from, to)) = around else { return at.max(heard) };
    let half = (to - from).abs() / 2.0;
    if from < to {
        // The clock runs a little ahead or behind, so it may not have jumped yet, or be before the start.
        let t = if heard >= to {
            heard - (to - from)
        } else if heard >= from {
            heard
        } else if at > from + half {
            heard + (to - from)
        } else {
            from
        };
        if t < at - half { t } else { at.max(t) }
    } else if heard >= to && heard < from {
        at.max(if heard < to + half { heard + (from - to) } else { from })
    } else {
        at.max(heard)
    }
}

/// The grid line `steps` away. From between two lines, the first step goes to the next line in that direction.
fn step(tempo: &TempoMap, from: f64, per_beat: i32, steps: i32) -> f64 {
    let size = PPQ as f64 / per_beat as f64;
    let line = tempo.ticks(from) / size;
    // Tolerance for rounding from ticks to seconds and back.
    let on = if steps > 0 { (line + 1e-3).floor() } else { (line - 1e-3).ceil() };
    tempo.seconds_f((on + steps as f64) * size)
}

/// `m:ss.mmm`
pub fn stamp(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Bar and beat, counted from one. Before the first bar there are none.
pub fn bar_beat(tempo: &TempoMap, seconds: f64) -> String {
    let beat = (tempo.beat(seconds) + 1e-4).floor();
    if beat < 0.0 { "–".into() } else { format!("{}.{}", beat as i64 / 4 + 1, beat as i64 % 4 + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::TempoChange;

    #[test]
    fn steps_follow_the_grid_across_tempo_changes() {
        let m = TempoMap {
            offset: 0.2,
            changes: vec![TempoChange { tick: 0, bpm: 120.0 }, TempoChange { tick: 4 * PPQ, bpm: 60.0 }],
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} is not {b}");
        near(step(&m, 0.2, 1, 1), 0.7);
        near(step(&m, 0.45, 1, 1), 0.7);
        near(step(&m, 0.45, 1, -1), 0.2);
        near(step(&m, 0.7, 4, -1), 0.575);
        near(step(&m, 1.7, 1, 2), 3.2);
        // Stepping forward and back must hit the same lines.
        let mut t = 0.2;
        for _ in 0..40 {
            t = step(&m, t, 3, 1);
        }
        for _ in 0..40 {
            t = step(&m, t, 3, -1);
        }
        near(t, 0.2);
    }

    #[test]
    fn a_loop_is_followed_by_a_clock_that_is_a_little_off() {
        for off in [-0.02, 0.0, 0.02] {
            let around = Some((10.0, 18.0));
            let (mut at, mut seen) = (10.0, vec![]);
            for i in 0..2000 {
                let t = i as f64 * 0.01;
                at = follow(at, 10.0 + t % 8.0 + off, around);
                assert!((10.0..18.0 + 1e-9).contains(&at), "{at}");
                seen.push(at);
            }
            let jumps = seen.windows(2).filter(|w| w[1] < w[0]).count();
            assert_eq!(jumps, 2, "{off}");
            assert!(seen.windows(2).all(|w| w[1] - w[0] < 0.06), "{off}");
            // On to a later part: from 12.5 to 18.
            let (mut at, mut last) = (12.0, 12.0);
            for i in 0..100 {
                let t = 12.0 + i as f64 * 0.01;
                at = follow(at, if t < 12.5 { t } else { t + 5.5 } + off, Some((18.0, 12.5)));
                assert!(at >= last && !(12.56..18.0 - 1e-9).contains(&at), "{off}: {at}");
                last = at;
            }
            assert!((last - 18.49 - off).abs() < 1e-6, "{last}");
        }
    }

    #[test]
    fn places_are_easy_to_read() {
        let m = TempoMap::constant(120.0, 1.0);
        assert_eq!(["0:01.000", "1:01.250"], [stamp(1.0), stamp(61.25)].each_ref().map(|s| s.as_str()));
        assert_eq!([bar_beat(&m, 0.5), bar_beat(&m, 1.0), bar_beat(&m, 3.5)], ["–", "1.1", "2.2"]);
    }
}
