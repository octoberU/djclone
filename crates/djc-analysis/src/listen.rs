use crate::{Onsets, evidence, find_beat};
use anyhow::{Result, bail};
use djc_audio::Clip;
use djc_core::TempoMap;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Heard {
    /// Tick 0 is the first bar at or after the start of the file.
    pub tempo: TempoMap,
    /// If false, the user should check the beat.
    pub sure: bool,
    /// Seconds.
    pub length: f64,
    /// See [`loudness_gain`].
    pub gain: f32,
}

/// Decodes a recording and finds its beat. `progress` is called with values from 0 to 1.
pub fn listen(path: &Path, progress: &(dyn Fn(f32) + Sync)) -> Result<Heard> {
    progress(0.0);
    let clip = Clip::load(path)?;
    if clip.seconds() < 5.0 {
        bail!("this recording is too short: it lasts {:.1} seconds, and at least 5 are needed", clip.seconds());
    }
    progress(0.3);
    let onsets = Onsets::new(&clip);
    progress(0.6);
    let (tempo, sure) = tempo(&onsets);
    let heard = Heard { tempo, sure, length: clip.seconds(), gain: loudness_gain(&clip) };
    progress(1.0);
    Ok(heard)
}

/// The tempo, and whether it is reliable.
fn tempo(onsets: &Onsets) -> (TempoMap, bool) {
    let beat = find_beat(onsets, None);
    // Silence and noise also give some tempo. 120 BPM is a better start than that.
    if evidence(onsets, beat.bpm) < 4.0 {
        return (TempoMap::constant(120.0, 0.0), false);
    }
    // Already within the first bar, except for rounding at its end.
    let first_bar = beat.offset.rem_euclid(240.0 / beat.bpm);
    (TempoMap::constant(beat.bpm, first_bar), beat.clarity > 1.3)
}

/// Gain to an RMS of 0.17, but limited to a peak of 0.98 and to 0.1 to 4.
pub fn loudness_gain(clip: &Clip) -> f32 {
    let mut sum = 0.0f64;
    let mut peak = 0.0f32;
    for f in &clip.frames {
        sum += (f[0] as f64).powi(2) + (f[1] as f64).powi(2);
        peak = peak.max(f[0].abs()).max(f[1].abs());
    }
    let rms = (sum / (clip.frames.len() * 2) as f64).sqrt() as f32;
    (0.17 / rms.max(1e-4)).min(0.98 / peak.max(1e-4)).clamp(0.1, 4.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{TempFile, clicks, noise};
    use std::sync::Mutex;

    #[test]
    fn a_metronome_is_heard_exactly() {
        let file = TempFile::new("clicks", &clicks(128.0, 0.37, 30.0));
        let steps = Mutex::new(vec![]);
        let heard = listen(file.path(), &|p| steps.lock().unwrap().push(p)).unwrap();
        assert!(heard.sure);
        assert!((heard.tempo.changes[0].bpm - 128.0).abs() < 0.03, "{heard:?}");
        let (beat, bar) = (60.0 / 128.0, 240.0 / 128.0);
        assert!((0.0..bar).contains(&heard.tempo.offset), "{heard:?}");
        let error = (heard.tempo.offset - 0.37 + beat / 2.0).rem_euclid(beat) - beat / 2.0;
        assert!(error.abs() < 0.005, "off by {error}: {heard:?}");
        assert!((heard.length - 30.0).abs() < 1e-6);
        let steps = steps.into_inner().unwrap();
        assert!(steps.is_sorted() && steps.first() == Some(&0.0) && steps.last() == Some(&1.0), "{steps:?}");
    }

    #[test]
    fn without_a_beat_the_answer_is_a_plain_guess() {
        let flat = |v: f32| Clip { rate: 48_000, frames: vec![[v; 2]; 48_000 * 8] };
        for (name, clip) in
            [("silence", flat(0.0)), ("dc", flat(0.5)), ("noise", noise(5.0, 11)), ("more-noise", noise(20.0, 12))]
        {
            let file = TempFile::new(name, &clip);
            let heard = listen(file.path(), &|_| {}).unwrap();
            assert_eq!((heard.sure, &heard.tempo), (false, &TempoMap::constant(120.0, 0.0)), "{name}");
            assert!((0.1..=4.0).contains(&heard.gain), "{name}: {heard:?}");
        }
    }

    #[test]
    fn short_files_are_refused_in_plain_words() {
        let file = TempFile::new("short", &noise(2.0, 5));
        let error = listen(file.path(), &|_| {}).unwrap_err().to_string();
        assert!(error.contains("too short") && error.contains("2.0 seconds"), "{error}");
    }

    #[test]
    fn gain_evens_out_loudness_without_clipping() {
        let flat = |v: f32| Clip { rate: 48_000, frames: vec![[v; 2]; 100] };
        assert!((loudness_gain(&flat(0.34)) - 0.5).abs() < 1e-3);
        assert_eq!((loudness_gain(&flat(0.0)), loudness_gain(&Clip::default())), (4.0, 4.0));
        let mut spike = flat(0.01);
        spike.frames[5] = [0.9; 2];
        assert!(loudness_gain(&spike) * 0.9 <= 0.981);
    }
}
