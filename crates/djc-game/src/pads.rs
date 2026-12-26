//! Plays the sample of a freestyle with every tap.

use djc_audio::AudioEngine;
use djc_core::{Compiled, CompiledNote};

/// How early the sound card is told about a zone, and about a tap of the bot. Seconds.
const AHEAD: f64 = 2.0;
const SOON: f64 = 0.12;

#[derive(Default)]
pub struct Pads {
    zone: Option<(f64, f64)>,
    /// Where the bot taps next.
    next: f64,
    at: f64,
}

/// The freestyle being played, or the next one.
fn coming(chart: &Compiled, now: f64) -> Option<&CompiledNote> {
    let near = chart.notes.iter().take_while(|n| n.start < now + AHEAD);
    near.into_iter().find(|n| n.kind.is_free() && n.end > now)
}

impl Pads {
    /// Call every frame. Without a chart the red lane belongs to the song again. `place` tells where in the song a
    /// time of the chart is.
    pub fn follow(&mut self, audio: &mut AudioEngine, chart: Option<&Compiled>, now: f64, place: impl Fn(f64) -> f64) {
        let zone = chart.and_then(|c| coming(c, now)).map(|n| (place(n.start), place(n.start) + n.end - n.start));
        if zone != self.zone {
            self.zone = zone;
            audio.freestyle(zone);
        }
    }

    /// The same, with the taps of the bot.
    pub fn play(&mut self, audio: &mut AudioEngine, chart: &Compiled, now: f64, place: impl Fn(f64) -> f64) {
        self.follow(audio, Some(chart), now, &place);
        if (now - self.at).abs() > 0.3 {
            self.next = now;
        }
        self.at = now;
        let tap = coming(chart, now).and_then(|n| n.steps.iter().copied().find(|&t| t >= self.next));
        if let Some(t) = tap.filter(|&t| t < now + SOON) {
            self.next = t + 1e-3;
            audio.tap(Some(place(t)));
        }
    }
}
