//! A mix of many clips, rendered while it plays. The editor sends a new [`Plan`] after every change. Saving uses the
//! same code.

use crate::Clip;
use crate::filter::Svf;
use crate::mixer::STEM_COUNT;
use std::sync::Arc;

/// Frames rendered at a time.
pub(crate) const CHUNK: usize = 128;
/// Rows with filter memory. Any further rows play without their filter.
const ROWS: usize = 64;
/// Half the length of the short crossfade at every edge, in frames. Two adjoining pieces of the same sound add up
/// to exactly the original there.
const EDGE: f64 = 72.0;

pub(crate) type Lanes = [[[f32; 2]; CHUNK]; STEM_COUNT];
pub(crate) const SILENT: Lanes = [[[0.0; 2]; CHUNK]; STEM_COUNT];

/// Part of a recording. All times are in frames of the plan.
#[derive(Clone, Debug)]
pub struct Piece {
    pub audio: Arc<Clip>,
    pub lane: usize,
    pub start: f64,
    pub end: f64,
    /// At time `t` it plays frame `offset + speed * t` of `audio`. A negative speed plays backwards.
    pub offset: f64,
    pub speed: f64,
    pub gain: f32,
    /// Start and length of the fade in, and end and length of the fade out.
    pub fade_in: (f64, f64),
    pub fade_out: (f64, f64),
}

impl Piece {
    fn level(&self, t: f64) -> f32 {
        // Difference of two ramps, so that adjoining pieces sum to 1 even if they are shorter than the ramps.
        let begun = |at: f64| ((t - at + EDGE) / (2.0 * EDGE)).clamp(0.0, 1.0);
        // Equal power, for crossfades between different songs.
        let fade = |d: f64, len: f64| {
            if len > 0.0 { ((d / len).clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin() } else { 1.0 }
        };
        self.gain
            * ((begun(self.start) - begun(self.end))
                * fade(t - self.fade_in.0, self.fade_in.1)
                * fade(self.fade_out.0 - t, self.fade_out.1)) as f32
    }
}

/// Automation: (frame, value) points with linear interpolation, constant outside of them.
#[derive(Clone, Debug, Default)]
pub struct Line(pub Vec<(f64, f32)>);

impl Line {
    fn value(&self, t: f64) -> Option<f32> {
        let next = self.0.partition_point(|p| p.0 <= t);
        let Some(a) = next.checked_sub(1).map(|i| self.0[i]) else { return self.0.first().map(|p| p.1) };
        let Some(b) = self.0.get(next) else { return Some(a.1) };
        Some(a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0)) as f32)
    }
}

/// One row of the mix.
#[derive(Clone, Debug, Default)]
pub struct Strip {
    pub gain: f32,
    pub pieces: Vec<Piece>,
    pub volume: Line,
    pub filter: Line,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub rate: u32,
    /// In frames.
    pub length: f64,
    pub strips: Vec<Strip>,
    /// Gain of each stem, on top of the rows.
    pub lanes: [Line; STEM_COUNT],
}

/// Filter state between chunks.
#[derive(Clone, Copy)]
pub(crate) struct Memory([[Svf; STEM_COUNT]; ROWS]);

impl Memory {
    pub const fn new() -> Self {
        const FRESH: Svf = Svf::new();
        Self([[FRESH; STEM_COUNT]; ROWS])
    }
}

impl Plan {
    /// Renders up to a chunk into `out`, which has to be silent, from frame `from` in steps of `step`. Runs on the
    /// audio thread, so it must not allocate.
    pub(crate) fn render(&self, memory: &mut Memory, from: f64, step: f64, frames: usize, out: &mut Lanes) {
        let last = from + step * frames as f64;
        let (low, high) = (from.min(last) - EDGE, from.max(last) + EDGE);
        for (i, strip) in self.strips.iter().enumerate() {
            let mut row = SILENT;
            let mut used = [false; STEM_COUNT];
            let wanted = |p: &&Piece| p.lane < STEM_COUNT;
            for p in strip.pieces.iter().filter(wanted).filter(|p| p.start < high && p.end > low) {
                used[p.lane] = true;
                for (n, o) in row[p.lane][..frames].iter_mut().enumerate() {
                    let t = from + step * n as f64;
                    let level = p.level(t);
                    if level > 0.0 {
                        let s = p.audio.sample(p.offset + p.speed * t);
                        *o = [o[0] + s[0] * level, o[1] + s[1] * level];
                    }
                }
            }
            let ends = |line: &Line, rest: f32| [line.value(from).unwrap_or(rest), line.value(last).unwrap_or(rest)];
            let (volume, filter) = (ends(&strip.volume, 1.0), ends(&strip.filter, 0.0));
            for lane in 0..STEM_COUNT {
                let svf = memory.0.get_mut(i).map(|m| &mut m[lane]);
                if !used[lane] {
                    svf.into_iter().for_each(|s| *s = Svf::new());
                    continue;
                }
                let mut svf = svf.filter(|_| filter != [0.0; 2]);
                for (n, (o, s)) in out[lane].iter_mut().zip(row[lane]).take(frames).enumerate() {
                    let k = n as f32 / frames as f32;
                    let s = svf
                        .as_mut()
                        .map_or(s, |f| f.sweep(s, filter[0] + (filter[1] - filter[0]) * k, self.rate as f32));
                    let gain = strip.gain * (volume[0] + (volume[1] - volume[0]) * k);
                    *o = [o[0] + s[0] * gain, o[1] + s[1] * gain];
                }
            }
        }
        for (line, lane) in self.lanes.iter().zip(out).filter(|(l, _)| !l.0.is_empty()) {
            for (n, o) in lane[..frames].iter_mut().enumerate() {
                let gain = line.value(from + step * n as f64).unwrap_or(1.0);
                *o = o.map(|v| v * gain);
            }
        }
    }

    /// The whole mix as the four stems of a song.
    pub fn bake(&self) -> [Vec<[f32; 2]>; STEM_COUNT] {
        let length = self.length.ceil() as usize;
        let mut out: [Vec<[f32; 2]>; STEM_COUNT] = std::array::from_fn(|_| Vec::with_capacity(length + CHUNK));
        let mut memory = Memory::new();
        while out[0].len() < length {
            let mut lanes = SILENT;
            self.render(&mut memory, out[0].len() as f64, 1.0, CHUNK, &mut lanes);
            out.iter_mut().zip(&lanes).for_each(|(o, l)| o.extend(l));
        }
        out.iter_mut().for_each(|o| o.truncate(length));
        out
    }

    pub fn seconds(&self) -> f64 {
        self.length / self.rate.max(1) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(frames: usize) -> Arc<Clip> {
        Arc::new(Clip {
            rate: 48_000,
            frames: (0..frames as u32)
                .map(|i| [(i.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5; 2])
                .collect(),
        })
    }
    fn piece(audio: &Arc<Clip>, start: f64, end: f64, offset: f64, speed: f64) -> Piece {
        Piece {
            audio: audio.clone(),
            lane: 0,
            start,
            end,
            offset,
            speed,
            gain: 1.0,
            fade_in: (start, 0.0),
            fade_out: (end, 0.0),
        }
    }
    fn plan(pieces: Vec<Piece>) -> Plan {
        Plan {
            rate: 48_000,
            length: 5000.0,
            strips: vec![Strip { gain: 1.0, pieces, ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn a_cut_sound_is_the_same_sound() {
        let a = noise(5000);
        let whole = plan(vec![piece(&a, 0.0, 5000.0, 0.0, 1.0)]).bake();
        assert!(whole[0][100..4900] == a.frames[100..4900]);
        let cut = plan(vec![
            piece(&a, 0.0, 2000.5, 0.0, 1.0),
            piece(&a, 2000.5, 2100.0, 0.0, 1.0),
            piece(&a, 2100.0, 5000.0, 0.0, 1.0),
        ])
        .bake();
        let worst = whole[0].iter().zip(&cut[0]).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max);
        assert!(worst < 1e-6, "{worst}");
    }

    #[test]
    fn pieces_move_turn_around_and_go_to_their_lane() {
        let a = noise(5000);
        let mut back = piece(&a, 1000.0, 2000.0, 3000.0, -1.0);
        back.lane = 2;
        let out = plan(vec![piece(&a, 3000.0, 4000.0, -3000.0, 1.0), back]).bake();
        assert_eq!(
            (out[0][3500], out[2][1500], out[2][3500], out[1][1500]),
            (a.frames[500], a.frames[1500], [0.0; 2], [0.0; 2])
        );
        assert_eq!(out[0][2900], [0.0; 2]);
    }

    #[test]
    fn fades_and_automation() {
        let flat = Arc::new(Clip { rate: 48_000, frames: vec![[1.0; 2]; 5000] });
        let mut p = piece(&flat, 0.0, 5000.0, 0.0, 1.0);
        p.fade_in = (0.0, 2000.0);
        let mut m = plan(vec![p]);
        assert!((m.bake()[0][1000][0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
        m.strips[0].volume = Line(vec![(2000.0, 1.0), (4000.0, 0.0)]);
        let out = m.bake();
        assert!((out[0][3000][0] - 0.5).abs() < 1e-3 && out[0][4500][0] == 0.0);
        m.lanes[0] = Line(vec![(1000.0, 1.0), (1001.0, 0.0)]);
        assert!(m.bake()[0][900][0] > 0.5 && m.bake()[0][1500][0] == 0.0);
        m.lanes = Default::default();
        // A highpass leaves nothing of a constant.
        m.strips[0].volume = Line::default();
        m.strips[0].filter = Line(vec![(0.0, 1.0)]);
        assert!(m.bake()[0][4000][0].abs() < 1e-3);
    }
}
