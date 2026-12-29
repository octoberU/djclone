//! Freestyle indicators follow the un-crossfaded stems, including in a live editor mix.
use crate::Music;
use crate::plan::{CHUNK, Memory, SILENT};

#[derive(Default)]
struct Detector {
    energy: f64,
    count: usize,
    elapsed: usize,
    spans: Vec<(f64, f64)>,
}

impl Detector {
    fn feed(&mut self, rate: u32, origin: f64, frames: &[[f32; 2]]) {
        let window = (rate / 50).max(1) as usize;
        for &[l, r] in frames {
            self.energy += (l * l + r * r) as f64 * 0.5;
            self.count += 1;
            if self.count == window {
                self.flush(rate, origin);
            }
        }
    }

    fn flush(&mut self, rate: u32, origin: f64) {
        if self.count == 0 {
            return;
        }
        let from = origin + self.elapsed as f64 / rate as f64;
        self.elapsed += self.count;
        let to = origin + self.elapsed as f64 / rate as f64;
        // 20 ms RMS windows. A lower release threshold and a short hold
        // keep drum transients and small dips from flickering on and off.
        let level = self.energy / self.count as f64;
        if let Some(last) = self.spans.last_mut().filter(|s| from - s.1 < 0.1) {
            if level > 0.0015_f64.powi(2) {
                last.1 = to;
            }
        } else if level > 0.003_f64.powi(2) {
            self.spans.push((from, to));
        }
        self.energy = 0.0;
        self.count = 0;
    }

    fn finish(mut self, rate: u32, origin: f64, end: f64) -> Vec<(f64, f64)> {
        self.flush(rate, origin);
        self.spans.retain_mut(|s| {
            s.1 = s.1.min(end);
            s.1 - s.0 >= 0.039_f64.min(end - origin)
        });
        self.spans
    }
}

impl Music {
    /// Green and blue activity in seconds, or None when only a combined track is available.
    /// Analyze only the requested interval. Call outside the audio callback.
    pub fn mix_activity(&self, from: f64, to: f64) -> Option<[Vec<(f64, f64)>; 2]> {
        let start = from.max(0.0);
        if let Some(plan) = &self.live {
            if !plan.strips.iter().flat_map(|s| &s.pieces).any(|p| matches!(p.lane, 0 | 2)) {
                return None;
            }
            let mut memory = Memory::new();
            let mut detectors = [Detector::default(), Detector::default()];
            let mut at = (start * plan.rate as f64).round() as usize;
            let stop = (to.min(plan.seconds()) * plan.rate as f64).round() as usize;
            while at < stop {
                let n = (stop - at).min(CHUNK);
                let mut lanes = SILENT;
                plan.render(&mut memory, at as f64, 1.0, n, &mut lanes);
                for (d, i) in detectors.iter_mut().zip([0, 2]) {
                    d.feed(plan.rate, start, &lanes[i][..n]);
                }
                at += n;
            }
            return Some(detectors.map(|d| d.finish(plan.rate, start, to)));
        }
        if self.stems[0].is_none() && self.stems[2].is_none() {
            return None;
        }
        Some([0, 2].map(|i| {
            let Some(clip) = &self.stems[i] else { return vec![] };
            let frame = |t: f64| ((t * clip.rate as f64).round() as usize).min(clip.frames.len());
            let mut detector = Detector::default();
            if let Some(slice) = clip.frames.get(frame(start)..frame(to)) {
                detector.feed(clip.rate, start, slice);
            }
            detector.finish(clip.rate, start, to)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Clip;

    #[test]
    fn live_mix_matches_the_saved_stems_with_muted_rows_and_a_late_start() {
        use crate::{Piece, Plan, Strip};
        let audio = std::sync::Arc::new(Clip { rate: 8000, frames: vec![[0.2; 2]; 8000] });
        let row = |lane, gain| Strip {
            gain,
            pieces: vec![Piece {
                audio: audio.clone(),
                lane,
                start: 4000.0,
                end: 7200.0,
                offset: 0.0,
                speed: 1.0,
                gain: 1.0,
                fade_in: (0.0, 0.0),
                fade_out: (0.0, 0.0),
            }],
            ..Default::default()
        };
        let plan = Plan { rate: 8000, length: 8000.0, strips: vec![row(0, 0.0), row(2, 1.0)], ..Default::default() };
        let saved =
            Music { stems: plan.bake().map(|frames| Some(Clip { rate: 8000, frames }.into())), ..Default::default() };
        let live = Music { live: Some(plan.into()), ..Default::default() };
        let cues = live.mix_activity(0.25, 0.75).unwrap();
        assert!(cues[0].is_empty());
        assert_eq!(cues[1], [(0.49, 0.75)]);
        assert_eq!(saved.mix_activity(0.25, 0.75), Some(cues));
    }

    #[test]
    fn distinguishes_stereo_activity_gaps_bleed_and_missing_stems() {
        let mut music = Music::default();
        assert_eq!(music.mix_activity(0.0, 1.0), None);
        let mut frames = vec![[0.0001; 2]; 1000];
        frames[100..300].fill([0.0, 0.2]);
        frames[340..400].fill([0.2, 0.0]);
        frames[800..].fill([0.1, -0.1]);
        music.stems[0] = Some(Clip { rate: 1000, frames }.into());
        music.stems[2] = Some(Clip { rate: 1000, frames: vec![[0.2; 2]; 750] }.into());
        assert_eq!(music.mix_activity(0.0, 0.9), Some([vec![(0.1, 0.4), (0.8, 0.9)], vec![(0.0, 0.75)]]));
        assert_eq!(music.mix_activity(1.0, 2.0), Some([vec![], vec![]]));
    }
}
