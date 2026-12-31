//! Fits the songs to one tempo, and updates the mix when a tempo is corrected.

use super::{Mix, Sound, extent};
use crate::{Project, Source, Timed};
use djc_core::{Chart, PPQ, TempoChange, TempoMap, Tick};
use std::sync::Arc;

/// Median tempo of a recording, weighted by time.
pub fn main_bpm(tempo: &TempoMap, length: f64) -> f64 {
    let ends = tempo.changes.iter().skip(1).map(|c| tempo.seconds(c.tick)).chain([length.max(tempo.offset)]);
    let mut parts: Vec<(f64, f64)> =
        tempo.changes.iter().zip(ends).map(|(c, end)| (c.bpm, (end - tempo.seconds(c.tick)).max(0.0))).collect();
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = parts.iter().map(|p| p.1).sum::<f64>() / 2.0;
    let mut passed = 0.0;
    parts
        .iter()
        .find(|p| {
            passed += p.1;
            passed >= half
        })
        .map_or(120.0, |p| p.0)
}

/// Nearest power of two.
fn octave(ratio: f64) -> f64 {
    ratio.log2().round().exp2()
}

#[derive(Clone, Debug, PartialEq)]
pub struct MatchedTempo {
    pub bpm: f64,
    /// Beats of the mix per beat of each song.
    pub folds: Vec<f64>,
}

/// The tempo of the fastest song. Half and double time count as equal, and song A decides which octave the grid uses.
pub fn match_tempo(sources: &[Source]) -> MatchedTempo {
    let bpm: Vec<f64> = sources.iter().map(|s| main_bpm(&s.tempo, s.length)).collect();
    let first = bpm.first().copied().unwrap_or(120.0);
    let folds: Vec<f64> = bpm.iter().map(|b| octave(first / b)).collect();
    let fastest = bpm.iter().zip(&folds).map(|(b, f)| b * f).fold(first, f64::max);
    MatchedTempo { bpm: fastest, folds }
}

/// Moves tick 0 `by` ticks later without moving any beat in time.
fn rebase(tempo: &TempoMap, by: Tick) -> TempoMap {
    let start = tempo.changes.iter().rev().find(|c| c.tick <= by).unwrap_or(&tempo.changes[0]);
    let later = tempo.changes.iter().filter(|c| c.tick > by.max(0)).map(|c| TempoChange { tick: c.tick - by, ..*c });
    TempoMap {
        offset: tempo.seconds(by),
        changes: std::iter::once(TempoChange { tick: 0, bpm: start.bpm }).chain(later).collect(),
    }
}

/// Time map from a recording to the mix.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// Pairs of (recording, stretched) seconds, linear in between. Starts at (0, 0) and ends with the end of the
    /// recording.
    pub knots: Vec<(f64, f64)>,
    /// First bar, in stretched seconds.
    pub first_bar: f64,
}

impl Fit {
    /// The speed that is furthest from 1.
    pub fn speed(&self) -> f64 {
        self.knots
            .windows(2)
            .map(|w| (w[1].0 - w[0].0) / (w[1].1 - w[0].1))
            .max_by(|a, b| a.ln().abs().total_cmp(&b.ln().abs()))
            .unwrap_or(1.0)
    }
}

impl Source {
    /// Stretches this recording so that its beats match a mix at `bpm`.
    pub fn fit(&self, bpm: f64) -> Fit {
        let per_tick = self.fold * 60.0 / bpm / PPQ as f64;
        let start = self.tempo.ticks(0.0);
        let played = |t: f64| (self.tempo.ticks(t) - start) * per_tick;
        let length = self.length.max(0.001);
        let mut knots = vec![(0.0, 0.0)];
        for c in &self.tempo.changes[1..] {
            let t = self.tempo.seconds(c.tick);
            if t > 0.0 && t < length {
                knots.push((t, played(t)));
            }
        }
        knots.push((length, played(length)));
        Fit { knots, first_bar: -start * per_tick }
    }
}

impl Mix {
    /// Multiplies all ticks and the tempo by `k`, so the music stays the same.
    fn scale(&mut self, k: f64) {
        let scale = |t: &mut Tick| *t = (*t as f64 * k).round() as Tick;
        for row in &mut self.rows {
            for c in &mut row.clips {
                [&mut c.at, &mut c.len, &mut c.from, &mut c.fade_in, &mut c.fade_out].into_iter().for_each(scale);
                c.repeat.iter_mut().for_each(scale);
                c.len = c.len.max(1);
            }
            row.volume.scale(k);
            row.filter.scale(k);
        }
        self.auto.iter_mut().for_each(|f| scale(&mut f.tick));
        self.start.iter_mut().chain(&mut self.end).for_each(scale);
        self.bpm *= k;
    }
}

fn scale_chart(chart: &mut Chart, k: f64) {
    use djc_core::NoteKind::*;
    let scale = |t: &mut Tick| *t = (*t as f64 * k).round() as Tick;
    for n in &mut chart.notes {
        scale(&mut n.tick);
        match &mut n.kind {
            Tap => {}
            Hold { len } | SlowScratch { len, .. } | FreeScratch { len } | Freestyle { len } => scale(len),
            Scratch { len, step, .. } => [len, step].into_iter().for_each(scale),
        }
    }
    chart.fader.iter_mut().for_each(|f| scale(&mut f.tick));
    chart.spikes.iter_mut().for_each(|s| [&mut s.tick, &mut s.len].into_iter().for_each(scale));
    chart
        .euphoria
        .iter_mut()
        .chain(chart.effects.iter_mut().map(|e| &mut e.span))
        .chain(&mut chart.free_fader)
        .chain(&mut chart.mix_green)
        .chain(&mut chart.mix_blue)
        .for_each(|s| [&mut s.tick, &mut s.len].into_iter().for_each(scale));
}

impl Project {
    /// Doubles or halves the grid without changing the sound.
    pub fn scale_grid(&mut self, k: f64) {
        let Some(mix) = &mut self.mix else { return };
        if k == 1.0 || !(20.0..=400.0).contains(&(mix.bpm * k)) {
            return;
        }
        mix.scale(k);
        self.sources.iter_mut().for_each(|s| s.fold *= k);
        self.charts.values_mut().for_each(|s| scale_chart(Arc::make_mut(&mut s.chart), k));
    }

    /// Resets the mix to the tempo of the fastest song.
    pub fn match_songs(&mut self) {
        let matched = match_tempo(&self.sources);
        let Some(first) = self.sources.first() else { return };
        self.scale_grid(1.0 / first.fold);
        let Some(mix) = &mut self.mix else { return };
        (mix.bpm, mix.fixed) = (matched.bpm, false);
        self.sources.iter_mut().zip(matched.folds).for_each(|(s, fold)| s.fold = fold);
    }

    /// Sets the tempo by hand.
    pub fn set_mix_bpm(&mut self, bpm: f64) {
        if let Some(mix) = &mut self.mix {
            (mix.bpm, mix.fixed) = (bpm, true);
        }
    }

    /// Replaces the timing of a song. Clips keep their position in beats of the song, so the audio moves until its
    /// beats are on the grid.
    pub fn set_timing(&mut self, song: usize, tempo: TempoMap, timed: Timed) {
        if tempo.validate().is_err() {
            return;
        }
        let Some(source) = self.sources.get_mut(song) else { return };
        let before = extent(source);
        let k = octave(main_bpm(&tempo, source.length) / main_bpm(&source.tempo, source.length));
        source.tempo = tempo;
        source.timed = timed;
        // With twice the beats for the same music, each counts half until the songs are matched again.
        source.fold /= k;
        let after = extent(source);
        let Some(mix) = &mut self.mix else { return };
        let grown = mix.rows.iter_mut().flat_map(|r| &mut r.clips).filter(|c| {
            matches!(c.sound, Sound::Song(v) if v.song == song)
                && c.repeat.is_none()
                && (c.from, c.from + c.len) == before
        });
        for c in grown {
            // Clips that spanned the whole song still do.
            c.at += after.0 - before.0;
            (c.from, c.len) = (after.0, (after.1 - after.0).max(1));
        }
        if !mix.fixed {
            self.match_songs();
        }
    }

    /// Moves the first bar of a song by some beats.
    pub fn move_bar(&mut self, song: usize, beats: i32) {
        if let Some(s) = self.sources.get(song) {
            self.set_timing(song, rebase(&s.tempo, beats * PPQ), Timed::Hand);
        }
    }

    /// Doubles or halves the number of beats in a song.
    pub fn scale_timing(&mut self, song: usize, k: f64) {
        let Some(s) = self.sources.get(song) else { return };
        let changes = s
            .tempo
            .changes
            .iter()
            .map(|c| TempoChange { tick: (c.tick as f64 * k).round() as Tick, bpm: c.bpm * k })
            .collect();
        self.set_timing(song, TempoMap { offset: s.tempo.offset, changes }, Timed::Hand);
    }

    /// Shifts all beats of a song by a time.
    pub fn shift_timing(&mut self, song: usize, seconds: f64) {
        let Some(s) = self.sources.get(song) else { return };
        self.set_timing(
            song,
            TempoMap { offset: s.tempo.offset + seconds, changes: s.tempo.changes.clone() },
            Timed::Hand,
        );
    }

    /// Switches a song to its stems.
    pub fn split(&mut self, song: usize) {
        if let (Some(mix), Some(source)) = (&mut self.mix, self.sources.get_mut(song)) {
            mix.split(song);
            source.stems = true;
        }
    }

    /// Start and end of a sound in ticks of the mix.
    pub fn extent(&self, sound: Sound) -> (Tick, Tick) {
        let Some(mix) = &self.mix else { return (0, 0) };
        match sound {
            Sound::Song(v) => self.sources.get(v.song).map_or((0, 0), extent),
            Sound::Sample(i) => {
                (0, mix.samples.get(i).map_or(0, |s| (s.length / mix.seconds_per_tick()).ceil() as Tick))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::source;
    use super::super::{Part, Route, Voice};
    use super::*;
    use crate::testing::project;

    fn mixed(a: f64, b: f64) -> Project {
        let mut p = project();
        p.sources = vec![source(a, 100.0), source(b, 100.0)];
        p.mix = Some(Mix::new(&mut p.sources));
        p
    }
    fn state(p: &Project) -> (f64, f64, f64) {
        (p.mix.as_ref().unwrap().bpm, p.sources[0].fold, p.sources[1].fold)
    }
    /// Position in the recording, in seconds, that is heard at a tick of the mix.
    fn heard(p: &Project, row: usize, tick: Tick) -> f64 {
        let c = &p.mix.as_ref().unwrap().rows[row].clips[0];
        let Sound::Song(v) = c.sound else { panic!() };
        let s = &p.sources[v.song];
        s.tempo.seconds_f((tick - c.at + c.from) as f64 / s.fold)
    }

    #[test]
    fn the_slower_song_is_sped_up() {
        for (a, b, want) in [
            (115.0, 153.0, (153.0, 1.0, 1.0)),
            (153.0, 115.0, (153.0, 1.0, 1.0)),
            (87.5, 175.0, (87.5, 1.0, 0.5)),
            (175.0, 87.5, (175.0, 1.0, 2.0)),
            (80.0, 153.0, (80.0, 1.0, 0.5)),
            (100.0, 153.0, (100.0, 1.0, 0.5)),
        ] {
            assert_eq!(state(&mixed(a, b)), want, "{a} and {b}");
        }
        assert_eq!(match_tempo(&[]).bpm, 120.0);
    }

    #[test]
    fn beats_of_both_songs_fall_on_the_grid() {
        let p = mixed(115.0, 153.0);
        for beat in [0, 1, 100] {
            assert!((heard(&p, 0, beat * PPQ) - (0.5 + beat as f64 * 60.0 / 115.0)).abs() < 1e-9);
            assert!((heard(&p, 1, beat * PPQ) - (0.5 + beat as f64 * 60.0 / 153.0)).abs() < 1e-9);
        }
        let fit = p.sources[0].fit(153.0);
        assert_eq!(fit.knots.len(), 2);
        assert!((fit.speed() - 153.0 / 115.0).abs() < 1e-9 && (fit.first_bar - 0.5 * 115.0 / 153.0).abs() < 1e-9);
        assert!((p.sources[1].fit(153.0).speed() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_changing_tempo_is_straightened() {
        let mut s = source(100.0, 60.0);
        s.tempo.changes.push(TempoChange { tick: 40 * PPQ, bpm: 125.0 });
        let fit = s.fit(125.0);
        // Every beat is 0.48 s long now.
        let at = |t: f64| {
            let i = fit.knots.windows(2).position(|w| t <= w[1].0).unwrap();
            let (a, b) = (fit.knots[i], fit.knots[i + 1]);
            a.1 + (t - a.0) / (b.0 - a.0) * (b.1 - a.1)
        };
        for beat in 0..80 {
            assert!((at(s.tempo.seconds(beat * PPQ)) - fit.first_bar - beat as f64 * 0.48).abs() < 1e-9, "{beat}");
        }
        assert_eq!(main_bpm(&s.tempo, 60.0), 125.0);
        assert_eq!(main_bpm(&s.tempo, 30.0), 100.0);
    }

    #[test]
    fn moving_the_first_beat_moves_the_sound() {
        let mut p = mixed(120.0, 120.0);
        p.shift_timing(0, 0.1);
        assert_eq!(p.sources[0].timed, Timed::Hand);
        assert!((heard(&p, 0, 0) - 0.6).abs() < 1e-9 && (heard(&p, 1, 0) - 0.5).abs() < 1e-9);
        p.move_bar(0, 1);
        assert!((heard(&p, 0, 0) - 1.1).abs() < 1e-9);
        p.move_bar(0, -2);
        assert!((heard(&p, 0, 0) - 0.1).abs() < 1e-9);
        assert_eq!(state(&p), (120.0, 1.0, 1.0));
    }

    #[test]
    fn bars_move_across_tempo_changes() {
        let t = TempoMap {
            offset: 1.0,
            changes: vec![TempoChange { tick: 0, bpm: 120.0 }, TempoChange { tick: 960, bpm: 60.0 }],
        };
        for by in [-480, 480, 960, 1920] {
            let r = rebase(&t, by);
            r.validate().unwrap();
            for tick in [2400, 9600] {
                assert!((r.seconds(tick - by) - t.seconds(tick)).abs() < 1e-9, "{by}");
            }
        }
    }

    #[test]
    fn twice_the_beats_double_the_grid() {
        let mut p = mixed(57.5, 153.0);
        assert_eq!(state(&p), (76.5, 1.0, 0.5));
        let id = p.mix.as_ref().unwrap().rows[0].clips[0].id;
        p.mix.as_mut().unwrap().slice(&[id], 960);
        let before = (heard(&p, 0, 480), heard(&p, 1, 480));
        p.scale_timing(0, 2.0);
        assert_eq!(state(&p), (153.0, 1.0, 1.0));
        assert_eq!(p.mix.as_ref().unwrap().rows[0].clips[1].at, 1920);
        assert!((heard(&p, 0, 960) - before.0).abs() < 1e-9 && (heard(&p, 1, 960) - before.1).abs() < 1e-9);
        // The notes are scaled too.
        assert_eq!(p.charts.values().next().unwrap().chart.notes[1].tick, 960);
    }

    #[test]
    fn a_typed_tempo_stays() {
        let mut p = mixed(115.0, 153.0);
        p.set_mix_bpm(140.0);
        p.set_timing(0, TempoMap::constant(100.0, 0.0), Timed::Tool);
        assert_eq!(state(&p), (140.0, 1.0, 1.0));
        p.scale_timing(1, 0.5);
        assert_eq!(state(&p), (140.0, 1.0, 2.0));
        p.match_songs();
        assert_eq!(state(&p), (100.0, 1.0, 1.0));
        p.scale_grid(2.0);
        assert_eq!(state(&p), (200.0, 2.0, 2.0));
        p.match_songs();
        assert_eq!(state(&p), (100.0, 1.0, 1.0));
    }

    #[test]
    fn whole_songs_stay_whole_when_the_timing_is_found() {
        let mut p = mixed(100.0, 120.0);
        p.set_timing(0, TempoMap::constant(120.0, 0.25), Timed::Tool);
        let c = &p.mix.as_ref().unwrap().rows[0].clips[0];
        assert_eq!((c.at, c.from, c.end()), (-240, -240, (99.75 * 2.0 * 480.0) as Tick));
        p.split(0);
        assert!(
            p.sources[0].stems && p.mix.as_ref().unwrap().rows[2].of == Some(Voice { song: 0, part: Part::Vocals })
        );
        assert_eq!(p.mix.as_ref().unwrap().rows[4].lane, Route::Blue);
        assert_eq!(p.extent(Sound::Sample(0)), (0, 0));
    }
}
