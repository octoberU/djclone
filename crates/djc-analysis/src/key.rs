//! Finds which notes a song uses, with the network of keysh by dmckean44 (see `key/README.md`).

mod net;
mod notes;

use djc_audio::Clip;
use djc_core::Scale;

/// Sample rate the network was trained with.
const RATE: u32 = 22_050;
/// Seconds of each excerpt.
const EXCERPT: f64 = 30.0;
/// About -60 dB.
const SILENCE: f32 = 0.001;
/// Below this probability the answer is wrong more often than right.
const SURE: f32 = 0.5;

/// `None` if there is less than a second of music.
pub fn find_scale(clip: &Clip) -> Option<Scale> {
    let keys = keys(clip)?;
    // For fitting two songs together, a major key and its relative minor are the same.
    let shares: [f32; 12] = std::array::from_fn(|n| keys[n] + keys[12 + (n + 9) % 12]);
    let (major, share) = shares.into_iter().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some(Scale { major: major as u8, sure: share >= SURE })
}

/// Probabilities of C major to B major, then C minor to B minor.
fn keys(clip: &Clip) -> Option<[f32; 24]> {
    let mut pictures = notes::Pictures::new();
    for (from, to) in excerpts(clip) {
        let frames = clip.frames[from..to].iter().map(|f| [(f[0] + f[1]) * 0.5; 2]).collect();
        let mono = Clip { rate: clip.rate, frames }.resampled(RATE);
        if mono.frames.len() >= RATE as usize {
            pictures.add(&mono.frames.iter().map(|f| f[0]).collect::<Vec<_>>());
        }
    }
    (!pictures.is_empty()).then(|| net::run(&pictures.rows()))
}

/// The parts the network was trained on: the first and last 30 seconds of the music and two in between.
fn excerpts(clip: &Clip) -> Vec<(usize, usize)> {
    let loud = |f: &[f32; 2]| ((f[0] + f[1]) * 0.5).abs() > SILENCE;
    let (Some(start), Some(end)) = (clip.frames.iter().position(loud), clip.frames.iter().rposition(loud)) else {
        return vec![];
    };
    let (start, end, one) = (start, end + 1, (EXCERPT * clip.rate as f64) as usize);
    let length = end - start;
    if length <= 2 * one {
        return vec![(start, end)];
    }
    let mut found: Vec<(usize, usize)> = vec![];
    let middle = |k: usize| start + one / 2 + (length - 2 * one) * k / 3;
    for from in [start, middle(1), middle(2), end - one] {
        match found.last_mut() {
            Some(last) if from <= last.1 => last.1 = from + one,
            _ => found.push((from, from + one)),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four chords of a major key and its scale on top, with a few overtones.
    fn tune(major: i32, seconds: usize) -> Clip {
        let rate = 44_100;
        let pitch = |n: i32| 261.63 * ((major + n) as f32 / 12.0).exp2();
        let chords = [[0, 4, 7], [-5, -1, 2], [-3, 0, 4], [-7, -3, 0]];
        let melody = [0, 2, 4, 5, 7, 9, 11, 12];
        let frames = (0..rate * seconds).map(|i| {
            let t = i as f32 / rate as f32;
            let bar = t as usize / 2;
            let mut notes = chords[bar % 4].map(pitch).to_vec();
            notes.extend([pitch(chords[bar % 4][0] - 12), pitch(melody[(t * 4.0) as usize * 3 % 8])]);
            let wave = |f: &f32| {
                (1..5).map(|k| (std::f32::consts::TAU * (f * k as f32 * t).fract()).sin() / k as f32).sum::<f32>()
            };
            [notes.iter().map(wave).sum::<f32>() * 0.08; 2]
        });
        Clip { rate: rate as u32, frames: frames.collect() }
    }

    #[test]
    fn a_tune_is_found_in_any_key() {
        for major in [0, 5, 10] {
            assert_eq!(find_scale(&tune(major, 16)), Some(Scale { major: major as u8, sure: true }));
        }
    }

    #[test]
    fn silence_has_no_key() {
        assert_eq!(find_scale(&Clip { rate: 48_000, frames: vec![[0.0; 2]; 200_000] }), None);
        let mut short = tune(0, 1);
        short.frames.truncate(20_000);
        assert_eq!(find_scale(&short), None);
    }

    #[test]
    fn long_songs_are_heard_in_parts() {
        let clip = |seconds: usize| Clip { rate: 1, frames: vec![[1.0; 2]; seconds] };
        assert_eq!(excerpts(&clip(50)), [(0, 50)]);
        assert_eq!(excerpts(&clip(120)), [(0, 30), (35, 85), (90, 120)]);
        assert_eq!(excerpts(&clip(240)), [(0, 30), (75, 105), (135, 165), (210, 240)]);
    }
}
