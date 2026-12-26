//! A sampler on one lane. Inside its zone the song on the lane is silent, and every tap plays the zone from its start.
//! Runs on the audio thread: no allocating in here.

use crate::mixer::Ramp;
use crate::plan::CHUNK;
use crate::scratch::{Groove, Needle};

/// Seconds in which the lane goes silent and comes back, before its zone starts and ends.
const EDGE: f64 = 0.004;
/// Seconds in which a tap ends the one before, and in which the last one fades after the zone.
const CHOKE: f32 = 0.004;
const FADE: f32 = 0.18;
/// Seconds that a tap may come late.
const LATE: f64 = 0.1;

#[derive(Clone, Copy)]
struct Voice {
    /// Song time that it plays, and where it ends.
    pos: f64,
    end: f64,
    level: Ramp,
    step: f32,
}

impl Voice {
    fn heard(&self) -> bool {
        self.level.now > 0.0 || self.level.target > 0.0
    }
    fn fade(&mut self, seconds: f32, rate: f32) {
        (self.level.target, self.step) = (0.0, 1.0 / (seconds * rate));
    }
}

pub(crate) struct Pad {
    zone: Option<(f64, f64)>,
    /// A tap that is still to come, in song time.
    next: Option<f64>,
    /// The last tap and the one before it, which fades out.
    voices: [Voice; 2],
    grooves: [Groove; 2],
    last: usize,
    song: Ramp,
}

impl Pad {
    pub fn new() -> Self {
        let voice = Voice { pos: 0.0, end: 0.0, level: Ramp::new(0.0), step: 1.0 };
        Self {
            zone: None,
            next: None,
            voices: [voice; 2],
            grooves: [Groove::new(), Groove::new()],
            last: 0,
            song: Ramp::new(1.0),
        }
    }

    pub fn set(&mut self, zone: Option<(f64, f64)>, rate: f32) {
        self.zone = zone;
        self.next = None;
        self.voices.iter_mut().filter(|v| v.level.target > 0.0).for_each(|v| v.fade(FADE, rate));
    }

    /// Plays the zone when the song gets to a time, or now.
    pub fn tap(&mut self, at: Option<f64>, rate: f32) {
        match at {
            Some(_) => self.next = at,
            None => self.start(rate),
        }
    }

    fn start(&mut self, rate: f32) {
        let Some((from, to)) = self.zone else { return };
        self.voices[self.last].fade(CHOKE, rate);
        self.last ^= 1;
        self.voices[self.last] =
            Voice { pos: from, end: to, level: Ramp { now: 0.0, target: 1.0 }, step: 1.0 / (0.001 * rate) };
    }

    /// Stops at once, for a jump of the song.
    pub fn cut(&mut self) {
        self.next = None;
        self.voices.iter_mut().for_each(|v| v.level = Ramp::new(0.0));
    }

    /// For another song, or another version of it.
    pub fn forget(&mut self) {
        self.grooves.iter_mut().for_each(Groove::forget);
    }

    /// Call before each chunk. `now` is the time of the song, and `cut` renders this lane, by the number of the chunk.
    pub fn prepare(&mut self, now: f64, count: usize, rate: f32, mut cut: impl FnMut(i64, &mut [[f32; 2]; CHUNK])) {
        let late = now + 0.5 * count as f64 / rate as f64;
        if self.next.is_some_and(|at| (at..at + LATE).contains(&late)) {
            self.next = None;
            self.start(rate);
        }
        if self.zone.is_none_or(|z| now >= z.1) && self.voices[self.last].level.target > 0.0 {
            self.voices[self.last].fade(FADE, rate);
        }
        for (v, groove) in self.voices.iter().zip(&mut self.grooves).filter(|(v, _)| v.heard()) {
            let at = v.pos * rate as f64;
            groove.hold(at, at + count as f64, &mut cut);
        }
    }

    /// The next frame of the lane, instead of the song's. `ramp` is the step for a fade of 4 ms.
    #[inline]
    pub fn next(&mut self, song: [f32; 2], now: f64, needle: &Needle, rate: f32, ramp: f32) -> [f32; 2] {
        let inside = self.zone.is_some_and(|z| (z.0 - EDGE..z.1 - EDGE).contains(&now));
        self.song.target = !inside as u8 as f32;
        let k = self.song.tick(ramp);
        let mut out = song.map(|v| v * k);
        for (v, groove) in self.voices.iter_mut().zip(&self.grooves).filter(|(v, _)| v.heard()) {
            if v.pos >= v.end - CHOKE as f64 && v.level.target > 0.0 {
                v.fade(CHOKE, rate);
            }
            let (s, k) = (needle.read(groove, v.pos * rate as f64, 1.0), v.level.tick(v.step));
            out = [out[0] + s[0] * k, out[1] + s[1] * k];
            v.pos += 1.0 / rate as f64;
        }
        out
    }
}
