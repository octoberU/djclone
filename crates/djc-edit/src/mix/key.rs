use super::main_bpm;
use crate::{Project, Source, Vocals};
use djc_core::Scale;

impl Source {
    /// Semitones the song sounds above its recording in a mix at `bpm`.
    fn raised(&self, bpm: f64) -> f64 {
        let speed = bpm / (main_bpm(&self.tempo, self.length) * self.fold);
        self.key as f64 + if self.keep_pitch { 0.0 } else { 12.0 * speed.log2() }
    }
}

impl Project {
    /// The notes of a song as they are heard in the mix. `None` until they are known.
    pub fn heard_scale(&self, song: usize) -> Option<Scale> {
        let (source, bpm) = (self.sources.get(song)?, self.mix.as_ref()?.bpm);
        let scale = source.scale?;
        let major = scale.major as i32 + source.raised(bpm).round() as i32;
        Some(Scale { major: major.rem_euclid(12) as u8, ..scale })
    }

    /// Semitones the vocals of a song are moved away from the rest of it. `None` while the notes of a song have to be
    /// found first.
    pub fn vocal_shift(&self, song: usize) -> Option<i32> {
        match self.sources.get(song)?.vocals {
            Vocals::Own => Some(0),
            Vocals::By(by) => Some(by),
            Vocals::Match => {
                let Some(other) = (0..self.sources.len()).find(|&s| s != song) else { return Some(0) };
                let bpm = self.mix.as_ref()?.bpm;
                let height = |s: usize| Some(self.sources[s].scale?.major as f64 + self.sources[s].raised(bpm));
                Some(Scale::shift((height(other)? - height(song)?).round() as i32))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mix::testing;

    #[test]
    fn vocals_follow_the_other_song() {
        let (mix, mut sources) = testing::mix();
        let scale = |major| Some(Scale { major, sure: true });
        sources[0].vocals = Vocals::Match;
        let mut p = Project {
            version: crate::PROJECT_VERSION,
            sources,
            song: crate::testing::song_file(),
            charts: Default::default(),
            mix: Some(mix),
        };
        assert_eq!((p.vocal_shift(0), p.vocal_shift(1)), (None, Some(0)));
        (p.sources[0].scale, p.sources[1].scale) = (scale(9), scale(11));
        assert_eq!((p.vocal_shift(0), p.vocal_shift(1)), (Some(2), Some(0)), "A major to B major");
        p.sources[1].key = -1;
        assert_eq!(p.vocal_shift(0), Some(1), "the other song is played lower");
        assert_eq!(p.heard_scale(1), scale(10));
        p.sources[0].key = 1;
        assert_eq!(p.vocal_shift(0), Some(0), "the whole song already fits");
        p.sources[0].vocals = Vocals::By(-4);
        assert_eq!(p.vocal_shift(0), Some(-4));
        // Like a record: a semitone is about 6 % faster.
        p.sources[0].vocals = Vocals::Match;
        (p.sources[0].key, p.sources[1].key) = (0, 0);
        p.sources[1].keep_pitch = false;
        let speed =
            p.mix.as_ref().unwrap().bpm / (main_bpm(&p.sources[1].tempo, p.sources[1].length) * p.sources[1].fold);
        assert_eq!(p.vocal_shift(0), Some(Scale::shift((2.0 + 12.0 * speed.log2()).round() as i32)));
    }
}
