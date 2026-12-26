//! Menu and feedback sounds. A recording in `assets/sfx` with the name of a sound, such as `star.mp3`, is used if it
//! exists, then one in the sound pack; `tools/menu_sounds.py` makes those. Otherwise the sound is synthesised at startup.

use djc_audio::{Clip, Pack};
use djc_core::Event;
use std::f32::consts::{PI, TAU};
use std::path::Path;
use std::sync::Arc;

pub struct Sfx {
    pub tick: Arc<Clip>,
    pub confirm: Arc<Clip>,
    pub back: Arc<Clip>,
    pub miss: Arc<Clip>,
    pub rewind: Arc<Clip>,
    /// Euphoria begins and ends.
    pub euphoria: Arc<Clip>,
    pub comedown: Arc<Clip>,
    /// A star landing on the results. During a song new stars are silent.
    pub star: Arc<Clip>,
    /// The drum roll while the score counts up, and the hit that ends it.
    pub roll: Arc<Clip>,
    pub slam: Arc<Clip>,
    /// The end of the results, after a good run and after any other.
    pub fanfare: Arc<Clip>,
    pub finish: Arc<Clip>,
    /// Changes of screen: a roller, torn paper, a record, and those named after their style.
    pub swipe: Arc<Clip>,
    pub tear: Arc<Clip>,
    pub scratch: Arc<Clip>,
    pub ripple: Arc<Clip>,
    pub flare: Arc<Clip>,
    pub glass: Arc<Clip>,
    pub ridges: Arc<Clip>,
    pub crates: Arc<Clip>,
    /// The needle coming down before a song.
    pub needle: Arc<Clip>,
    /// The camera diving into the record.
    pub dive: Arc<Clip>,
    /// The logo hitting the wall on the title screen, and leaving that screen.
    pub boom: Arc<Clip>,
    pub start: Arc<Clip>,
    /// Another poster comes up.
    pub page: Arc<Clip>,
    /// A move is put into a song.
    pub thud: Arc<Clip>,
}

/// Seconds until the drum roll ends.
pub const ROLL: f32 = 1.3;

/// Deterministic white noise.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

fn render(rate: u32, seconds: f32, mut f: impl FnMut(f32) -> [f32; 2]) -> Arc<Clip> {
    let n = (seconds * rate as f32) as usize;
    let fade = rate as f32 * 0.004;
    let frames = (0..n)
        .map(|i| {
            // Fade out, so it does not end in a click.
            let tail = ((n - i) as f32 / fade).min(1.0);
            f(i as f32 / rate as f32).map(|v| v * tail)
        })
        .collect();
    Arc::new(Clip { rate, frames })
}

/// Detuned sawtooths through a closing low-pass filter: a club music stab.
struct Stab {
    rate: f32,
    phase: Vec<(f32, f32, f32)>,
    low: [[f32; 2]; 2],
}

impl Stab {
    fn new(rate: u32, notes: &[f32]) -> Self {
        const DETUNE: [f32; 5] = [-0.0085, -0.0040, 0.0, 0.0044, 0.0079];
        let phase = notes
            .iter()
            .enumerate()
            .flat_map(|(n, f)| {
                DETUNE
                    .iter()
                    .enumerate()
                    .map(move |(i, d)| (((n * 5 + i) as f32 * 0.618).fract(), f * (1.0 + d), i as f32 / 4.0))
            })
            .collect();
        Self { rate: rate as f32, phase, low: [[0.0; 2]; 2] }
    }

    /// The next frame, with the low-pass at `cutoff` hertz.
    fn next(&mut self, cutoff: f32) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (p, f, side) in &mut self.phase {
            let step = *f / self.rate;
            *p = (*p + step).fract();
            // PolyBLEP: rounds off the jump of the sawtooth, which would alias at high notes.
            let edge = if *p < step {
                let t = *p / step;
                t + t - t * t - 1.0
            } else if *p > 1.0 - step {
                let t = (*p - 1.0) / step;
                t * t + t + t + 1.0
            } else {
                0.0
            };
            let v = 2.0 * *p - 1.0 - edge;
            out[0] += v * (1.0 - 0.7 * *side);
            out[1] += v * (0.3 + 0.7 * *side);
        }
        let k = 1.0 - (-TAU * cutoff / self.rate).exp();
        let loud = 1.0 / (self.phase.len() as f32).sqrt();
        std::array::from_fn(|c| {
            self.low[0][c] += (out[c] * loud - self.low[0][c]) * k;
            self.low[1][c] += (self.low[0][c] - self.low[1][c]) * k;
            self.low[1][c]
        })
    }
}

/// Scales a clip to a peak level.
fn level(clip: Arc<Clip>, peak: f32) -> Arc<Clip> {
    let now = clip.frames.iter().flatten().fold(1e-6f32, |m, v| m.max(v.abs()));
    Arc::new(Clip { rate: clip.rate, frames: clip.frames.iter().map(|f| f.map(|v| v * peak / now)).collect() })
}

/// State variable band-pass whose frequency may change every sample.
#[derive(Clone, Copy, Default)]
struct Band {
    low: f32,
    band: f32,
}

impl Band {
    fn next(&mut self, input: f32, f: f32, narrow: f32, rate: u32) -> f32 {
        let k = 2.0 * (PI * (f / rate as f32).min(0.16)).sin();
        self.low += k * self.band;
        let high = input - self.low - narrow * self.band;
        self.band += k * high;
        self.band
    }
}

/// Chords one after another: (start, length, notes in hertz).
fn tune(rate: u32, seconds: f32, bright: f32, chords: &[(f32, f32, &[f32])]) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0f32; 2]; (seconds * rate as f32) as usize];
    for &(from, len, notes) in chords {
        let mut stab = Stab::new(rate, notes);
        let start = (from * rate as f32) as usize;
        for (i, o) in out.iter_mut().skip(start).enumerate() {
            let t = i as f32 / rate as f32;
            let env = (t * 220.0).min(1.0) * (-(t - len).max(0.0) * 9.0).exp() * (0.62 + 0.38 * (-t * 7.0).exp());
            if env < 1e-4 && t > len {
                break;
            }
            let v = stab.next(500.0 + bright * (-t * 3.0).exp());
            (o[0], o[1]) = (o[0] + v[0] * env, o[1] + v[1] * env);
        }
    }
    out
}

/// The recording of a sound in the pack, if there is one.
fn packed(pack: &Pack, name: &str, rate: u32) -> Option<Arc<Clip>> {
    let bytes = pack.get(&format!("sfx/{name}.wav"))?.to_vec();
    match Clip::decode(bytes, "wav") {
        Ok(clip) => Some(Arc::new(clip.resampled(rate))),
        Err(e) => {
            log::warn!("{name} in the sound pack: {e:#}");
            None
        }
    }
}

/// The recording that replaces a sound, if there is one.
fn recording(root: &Path, name: &str, rate: u32) -> Option<Arc<Clip>> {
    let file = ["wav", "flac", "ogg", "mp3"]
        .map(|kind| root.join("assets/sfx").join(format!("{name}.{kind}")))
        .into_iter()
        .find(|f| f.is_file())?;
    match Clip::load(&file) {
        Ok(clip) => Some(Arc::new(clip.resampled(rate))),
        Err(e) => {
            log::warn!("{}: {e:#}", file.display());
            None
        }
    }
}

impl Sfx {
    pub fn load(root: &Path, rate: u32) -> Self {
        let mut all = Self::new(rate);
        let pack = Pack::load(&root.join(Pack::FILE)).unwrap_or_else(|e| {
            log::warn!("{e:#}");
            Pack::default()
        });
        for (name, clip) in all.named() {
            if let Some(found) = recording(root, name, rate).or_else(|| packed(&pack, name, rate)) {
                *clip = found;
            }
        }
        all
    }

    /// The sound of something that happened while playing, if it has one.
    pub fn of(&self, e: &Event) -> Option<&Arc<Clip>> {
        Some(match *e {
            Event::Stray { .. } | Event::MixLost => &self.miss,
            Event::StreakLost { streak } if streak >= 8 => &self.miss,
            Event::EuphoriaStarted => &self.euphoria,
            Event::EuphoriaEnded => &self.comedown,
            Event::Rewound { .. } => &self.rewind,
            _ => return None,
        })
    }

    fn named(&mut self) -> [(&'static str, &mut Arc<Clip>); 26] {
        [
            ("tick", &mut self.tick),
            ("confirm", &mut self.confirm),
            ("back", &mut self.back),
            ("miss", &mut self.miss),
            ("rewind", &mut self.rewind),
            ("euphoria", &mut self.euphoria),
            ("comedown", &mut self.comedown),
            ("star", &mut self.star),
            ("roll", &mut self.roll),
            ("slam", &mut self.slam),
            ("fanfare", &mut self.fanfare),
            ("finish", &mut self.finish),
            ("swipe", &mut self.swipe),
            ("tear", &mut self.tear),
            ("scratch", &mut self.scratch),
            ("ripple", &mut self.ripple),
            ("flare", &mut self.flare),
            ("glass", &mut self.glass),
            ("ridges", &mut self.ridges),
            ("crates", &mut self.crates),
            ("needle", &mut self.needle),
            ("dive", &mut self.dive),
            ("boom", &mut self.boom),
            ("start", &mut self.start),
            ("page", &mut self.page),
            ("thud", &mut self.thud),
        ]
    }

    pub fn new(rate: u32) -> Self {
        let decay = |t: f32, k: f32| (-t * k).exp();
        let mut noise = Noise(1);
        let mut low = 0.0;
        // Vinyl flick: filtered noise with a falling pitch.
        let tick = render(rate, 0.07, |t| {
            low += (noise.next() - low) * 0.45;
            let v = low * decay(t, 70.0) * 0.5 + (TAU * (900.0 - 3000.0 * t) * t).sin() * decay(t, 90.0) * 0.28;
            [v; 2]
        });
        let confirm = render(rate, 0.35, |t| {
            let note = |f: f32, at: f32| {
                if t < at { 0.0 } else { ((TAU * f * t).sin() + 0.3 * (TAU * 2.0 * f * t).sin()) * decay(t - at, 14.0) }
            };
            let v = 0.26 * (note(523.25, 0.0) + note(783.99, 0.05));
            [v, v]
        });
        let back = render(rate, 0.25, |t| [(TAU * (420.0 - 700.0 * t) * t).sin() * decay(t, 18.0) * 0.32; 2]);
        let mut noise = Noise(5);
        let mut held = 0.0;
        let miss = render(rate, 0.16, |t| {
            // Sample-and-hold noise, like a skipping needle.
            if noise.next() > 0.75 {
                held = noise.next();
            }
            [(held * 0.5 + (TAU * 92.0 * t).sin() * 0.6) * decay(t, 26.0) * 0.5; 2]
        });
        let mut noise = Noise(9);
        let mut phase = 0.0;
        let rewind = render(rate, 0.6, |t| {
            // A record dragged backwards: pitch rises, wobbles, then drops.
            let f = 180.0 + 900.0 * (t * 5.2).sin().abs() * (1.0 - t / 0.6);
            phase += f / rate as f32;
            let saw = phase.fract() * 2.0 - 1.0;
            let v = (saw * 0.35 + noise.next() * 0.25) * (t * 30.0).min(1.0) * (1.0 - t / 0.6) * 0.55;
            [v * (0.8 + 0.2 * (t * 20.0).sin()), v]
        });
        let mut noise = Noise(12);
        let mut swept = [0.0; 2];
        let euphoria = render(rate, 1.4, |t| {
            let k = (0.02 + t * 0.5).min(0.6);
            let chord: f32 = [261.63, 329.63, 392.0, 523.25, 659.25]
                .iter()
                .enumerate()
                .map(|(i, f)| (TAU * f * t + i as f32).sin())
                .sum();
            let env = (t * 9.0).min(1.0) * decay(t, 2.4);
            swept.iter_mut().for_each(|s| *s += (noise.next() - *s) * k);
            [chord * 0.085 * env + swept[0] * 0.22 * env, chord * 0.085 * env + swept[1] * 0.22 * env]
        });
        // Air that closes over a falling tone.
        let (mut noise, mut band) = ([Noise(13), Noise(14)], [Band::default(); 2]);
        let comedown = render(rate, 0.8, |t| {
            let env = (t * 60.0).min(1.0) * decay(t, 4.5);
            let fall = (TAU * (48.0 * t + 27.0 * (1.0 - (-t * 6.0).exp()))).sin() * 0.4;
            std::array::from_fn(|c| {
                (band[c].next(noise[c].next(), 250.0 + 4500.0 * decay(t, 5.0), 0.8, rate) * 0.8 + fall) * env
            })
        });
        // A kick, a snap of noise and a bright open chord.
        let mut noise = Noise(21);
        let mut stab = Stab::new(rate, &[392.0, 587.33, 783.99]);
        let mut before = 0.0;
        let star = render(rate, 0.85, |t| {
            let kick = (TAU * (52.0 * t + 118.0 / 26.0 * (1.0 - (-t * 26.0).exp()))).sin() * decay(t, 11.0) * 0.50;
            let n = noise.next();
            let snap = (n - std::mem::replace(&mut before, n)) * decay(t, 55.0) * 0.16;
            let chord = stab.next(700.0 + 7000.0 * decay(t, 9.0));
            let env = (t * 400.0).min(1.0) * decay(t, 6.5) * 0.36;
            chord.map(|v| v * env + kick + snap)
        });
        let mut noise = Noise(33);
        let mut body = 0.0;
        let roll = render(rate, ROLL, |t| {
            // 27 slightly uneven strokes a second, getting louder.
            let k = t / ROLL;
            let stroke = t * 27.0 + 0.10 * (t * 61.0).sin();
            let since = stroke.fract() / 27.0;
            let hand = if (stroke as u32).is_multiple_of(2) { 1.0 } else { 0.78 };
            body += (noise.next() - body) * 0.55;
            let v = (body * decay(since, 34.0) * 0.55 + (TAU * 190.0 * since).sin() * decay(since, 48.0) * 0.45) * hand;
            [v * (0.16 + 0.55 * k * k); 2]
        });
        // Short and round, because it is heard over the music and often.
        let mut noise = Noise(43);
        let thud = render(rate, 0.32, |t| {
            let kick = (TAU * (52.0 * t + 95.0 / 34.0 * (1.0 - (-t * 34.0).exp()))).sin() * decay(t, 13.0) * 0.72;
            let snap = noise.next() * decay(t, 130.0) * 0.16 + (TAU * 1240.0 * t).sin() * decay(t, 70.0) * 0.07;
            [kick + snap; 2]
        });
        let mut noise = [Noise(41), Noise(42)];
        let mut last = [0.0; 2];
        let slam = render(rate, 1.3, |t| {
            let kick = (TAU * (44.0 * t + 150.0 / 20.0 * (1.0 - (-t * 20.0).exp()))).sin() * decay(t, 6.0) * 0.62;
            std::array::from_fn(|c| {
                let n = noise[c].next();
                let hiss = n - std::mem::replace(&mut last[c], n) * 0.9;
                kick + hiss * (decay(t, 5.0) * 0.10 + decay(t, 40.0) * 0.12)
            })
        });
        // Four short chords up the arpeggio into a long one.
        let (c4, e4, g4, c5, e5, g5, c6) = (261.63, 329.63, 392.0, 523.25, 659.26, 783.99, 1046.5);
        let brass = tune(
            rate,
            2.9,
            5200.0,
            &[
                (0.0, 0.09, &[g4, g4 / 2.0]),
                (0.13, 0.09, &[c5, c4]),
                (0.26, 0.09, &[e5, e4]),
                (0.39, 0.17, &[g5, c5, g4]),
                (0.64, 1.35, &[c6, g5, e5, c5, c4, c4 / 2.0]),
            ],
        );
        let mut noise = [Noise(51), Noise(52)];
        let mut last = [0.0; 2];
        let mut at = brass.iter();
        let fanfare = render(rate, 2.9, |t| {
            let tones = at.next().copied().unwrap_or_default();
            let long = t - 0.64;
            let kick = if long > 0.0 {
                (TAU * (49.0 * long + 6.0 * (1.0 - (-long * 22.0).exp()))).sin() * decay(long, 5.0) * 0.40
            } else {
                0.0
            };
            std::array::from_fn(|c| {
                let n = noise[c].next();
                let hiss = n - std::mem::replace(&mut last[c], n) * 0.92;
                let crash = if long > 0.0 { hiss * decay(long, 2.4) * 0.085 } else { 0.0 };
                tones[c] * 0.38 + kick + crash
            })
        });
        let (f3, a3, g3) = (174.61, 220.0, 196.0);
        let soft = tune(rate, 1.9, 1300.0, &[(0.0, 0.20, &[f3, a3, c4]), (0.30, 0.75, &[c4 / 2.0, g3, c4, e4])]);
        let mut at = soft.iter();
        let finish = render(rate, 1.9, |_| at.next().copied().unwrap_or_default().map(|v| v * 0.42));
        // Paint roller: noise through a filter that opens and closes.
        let (mut noise, mut band) = ([Noise(61), Noise(62)], [Band::default(); 2]);
        let swipe = render(rate, 0.42, |t| {
            let k = t / 0.42;
            let f = 500.0 + 2600.0 * (k * PI).sin().powi(2);
            let env = (k * PI).sin().powf(1.6) * (0.8 + 0.2 * (t * 190.0).sin());
            let pan = [1.0 - 0.5 * k, 0.5 + 0.5 * k];
            std::array::from_fn(|c| band[c].next(noise[c].next(), f, 0.9, rate) * env * pan[c] * 0.55)
        });
        // Tearing paper: noise in random bursts.
        let (mut noise, mut band, mut grip) = (Noise(64), Band::default(), 0.0f32);
        let tear = render(rate, 0.40, |t| {
            let k = t / 0.40;
            if noise.next() > 0.994 - 0.010 * k {
                grip = 1.0;
            }
            grip *= 0.9965;
            let v = band.next(noise.next(), 1700.0 + 1900.0 * k, 0.55, rate)
                * (0.22 + 0.9 * grip)
                * (t * 60.0).min(1.0)
                * (1.0 - k).powf(0.6)
                * 0.62;
            [v; 2]
        });
        // Scratch: there and back twice.
        let (mut noise, mut band, mut phase) = (Noise(65), [Band::default(); 2], 0.0f32);
        let scratch = render(rate, 0.62, |t| {
            let speed = if t < 0.13 {
                (t / 0.13 * PI).sin()
            } else if t < 0.27 {
                -0.8 * ((t - 0.13) / 0.14 * PI).sin()
            } else if t < 0.62 {
                1.25 * ((t - 0.27) / 0.35 * PI).sin().powf(0.8)
            } else {
                0.0
            };
            let fast = speed.abs();
            phase += 330.0 * fast / rate as f32;
            let tone = phase.fract() * 2.0 - 1.0 + 0.6 * ((phase * 1.5).fract() * 2.0 - 1.0);
            let raw = tone * 0.5 + noise.next() * 0.35;
            let f = 350.0 + 2300.0 * fast;
            let v = (band[0].next(raw, f, 0.45, rate) + 0.6 * band[1].next(raw, f * 2.1, 0.5, rate))
                * fast.powf(0.7)
                * 0.62;
            [v; 2]
        });
        // The needle lands, then the groove crackles until the music starts.
        let (mut noise, mut low) = (Noise(66), 0.0);
        let mut click = 0.0f32;
        let needle = render(rate, 1.5, |t| {
            let bump = (TAU * 58.0 * t).sin() * decay(t, 26.0) * 0.55
                + if t > 0.045 { (TAU * 84.0 * (t - 0.045)).sin() * decay(t - 0.045, 40.0) * 0.25 } else { 0.0 };
            if noise.next() > 0.9992 {
                click = 0.35 * noise.next();
            }
            click *= 0.86;
            low += (noise.next() - low) * 0.25;
            let v = bump + (click + low * 0.030) * (t * 20.0).min(1.0) * (1.0 - t / 1.5);
            [v; 2]
        });
        Self {
            dive: level(swipe.clone(), 0.5),
            boom: level(slam.clone(), 0.6),
            start: level(confirm.clone(), 0.4),
            page: level(swipe.clone(), 0.12),
            ripple: level(swipe.clone(), 0.42),
            flare: level(swipe.clone(), 0.42),
            glass: level(swipe.clone(), 0.42),
            ridges: level(swipe.clone(), 0.42),
            crates: level(swipe.clone(), 0.42),
            tick,
            confirm,
            back,
            miss,
            rewind,
            euphoria,
            comedown: level(comedown, 0.35),
            star,
            roll,
            slam,
            fanfare,
            finish,
            swipe: level(swipe, 0.42),
            tear: level(tear, 0.42),
            scratch: level(scratch, 0.50),
            needle: level(needle, 0.55),
            thud: level(thud, 0.75),
        }
    }

    /// A metronome loop for calibration: one click per beat, the first of each bar higher.
    pub fn metronome(rate: u32, bpm: f64, beats: usize) -> Clip {
        let beat = 60.0 / bpm;
        let frames = (0..(beat * beats as f64 * rate as f64) as usize)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let n = (t / beat) as usize;
                let u = (t - n as f64 * beat) as f32;
                let f = if n.is_multiple_of(4) { 1900.0 } else { 1300.0 };
                [(TAU * f * u).sin() * (-u * 110.0).exp() * 0.7; 2]
            })
            .collect();
        Clip { rate, frames }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_finite_and_do_not_clip() {
        let mut s = Sfx::new(48_000);
        for (name, c) in s.named() {
            let peak = c.frames.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak.is_finite() && peak > 0.05 && peak < 1.0, "{name} peaks at {peak}");
        }
    }

    #[test]
    fn a_recording_replaces_the_sound_of_its_name() {
        let root = std::env::temp_dir().join(format!("djclone-sfx-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets/sfx")).unwrap();
        std::fs::write(root.join("assets/sfx/star.wav"), crate::capture::silence(1)).unwrap();
        std::fs::write(root.join("assets/sfx/slam.mp3"), "not a sound").unwrap();
        let silent = crate::capture::silence(1);
        let pack = Pack::new([("sfx/tick.wav".into(), silent), ("sfx/star.wav".into(), b"not used".to_vec())]);
        std::fs::write(root.join(Pack::FILE), pack.to_bytes()).unwrap();
        let (s, plain) = (Sfx::load(&root, 48_000), Sfx::new(48_000));
        assert!(s.star.frames.iter().flatten().all(|v| *v == 0.0));
        assert!(s.tick.frames.iter().flatten().all(|v| *v == 0.0), "from the pack");
        assert!(s.slam.frames == plain.slam.frames, "a broken file changes nothing");
        _ = std::fs::remove_dir_all(root);
    }
}
