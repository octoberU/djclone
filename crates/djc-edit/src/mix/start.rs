//! Presets for a new mix.

use super::{BAR, Clip, Mix, Part, Voice, alternate, paint_fader, set_fader};
use crate::Project;
use djc_core::{FaderPos, Tick};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Alternate between the two songs.
    Swap {
        bars: Tick,
    },
    /// Song A, both for `blend` bars, then song B.
    OneAfterTheOther {
        blend: Tick,
    },
    /// Vocals of one song over the instruments of the other. Needs stems.
    Sing {
        song: usize,
    },
    Together,
}

impl Project {
    /// Whether [`Start::Sing`] can be used.
    pub fn has_stems(&self) -> bool {
        self.mix.as_ref().is_some_and(|m| {
            (0..self.sources.len()).all(|song| m.rows.iter().any(|r| r.of == Some(Voice { song, part: Part::Vocals })))
        })
    }

    /// Applies a preset. Replaces the crossfades of every difficulty.
    pub fn start_with(&mut self, start: Start) {
        let Some(mix) = &mut self.mix else { return };
        for r in &mut mix.rows {
            r.solo = false;
            r.mute = matches!((start, r.of), (Start::Sing { song }, Some(v)) if (v.song == song) != (v.part == Part::Vocals));
        }
        mix.auto.clear();
        // Clips may move, which makes the old ends meaningless.
        (mix.start, mix.end) = (None, None);
        let end = mix.clips().map(Clip::end).max().unwrap_or(0);
        let fader = match start {
            Start::Swap { bars } => alternate(bars * BAR, end),
            Start::OneAfterTheOther { blend } => mix.line_up(blend * BAR),
            Start::Sing { .. } | Start::Together => vec![],
        };
        for sheet in self.charts.values_mut() {
            Arc::make_mut(&mut sheet.chart).fader = fader.clone();
        }
    }
}

impl Mix {
    /// Moves song B to overlap the end of song A, and returns the crossfades.
    fn line_up(&mut self, blend: Tick) -> Vec<djc_core::FaderChange> {
        let clips = |m: &Mix, song: usize| {
            m.rows
                .iter()
                .filter(|r| r.of.is_some_and(|v| v.song == song))
                .flat_map(|r| &r.clips)
                .cloned()
                .collect::<Vec<_>>()
        };
        let (a, b) = (clips(self, 0), clips(self, 1));
        let (Some(end), Some(start)) = (a.iter().map(Clip::end).max(), b.iter().map(|c| c.at).min()) else {
            return vec![];
        };
        // Align the first bar line of song B to the grid.
        let enter = ((end - blend) / BAR * BAR).max(0);
        let ids: Vec<u32> = b.iter().map(|c| c.id).collect();
        let first_bar = (start + BAR - 1).div_euclid(BAR) * BAR;
        self.move_clips(&ids, enter - first_bar, 0);
        let mut fader = vec![];
        paint_fader(&mut fader, 0, enter, FaderPos::Left);
        set_fader(&mut fader, end / BAR * BAR, FaderPos::Right);
        fader
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::mix;
    use super::*;
    use djc_core::FaderPos::*;

    fn project() -> Project {
        let (mix, sources) = mix();
        let mut p = crate::testing::project();
        (p.sources, p.mix) = (sources, Some(mix));
        p
    }
    fn fader(p: &Project) -> Vec<(Tick, FaderPos)> {
        p.charts.values().next().unwrap().chart.fader.iter().map(|f| (f.tick, f.pos)).collect()
    }

    #[test]
    fn swapping() {
        let mut p = project();
        p.start_with(Start::Swap { bars: 8 });
        assert_eq!(fader(&p)[..3], [(0, Left), (8 * BAR, Right), (16 * BAR, Left)]);
        p.start_with(Start::Together);
        assert!(fader(&p).is_empty());
    }

    #[test]
    fn one_song_leads_into_the_other() {
        let mut p = project();
        p.start_with(Start::OneAfterTheOther { blend: 8 });
        let m = p.mix.as_ref().unwrap();
        let (a, b) = (&m.rows[0].clips[0], &m.rows[1].clips[0]);
        // Song B is still on the grid, and its first bar is 8 to 9 bars before the end of song A.
        assert_eq!((b.at - b.from) % BAR, 0);
        let enter = b.at - b.from;
        assert!((8 * BAR..9 * BAR).contains(&(a.end() - enter)), "{enter}");
        assert_eq!(fader(&p), [(0, Left), (enter, Center), (a.end() / BAR * BAR, Right)]);
    }

    #[test]
    fn singing_over_the_other_song() {
        let mut p = project();
        assert!(!p.has_stems());
        let m = p.mix.as_mut().unwrap();
        m.split(0);
        m.split(1);
        assert!(p.has_stems());
        p.start_with(Start::Sing { song: 0 });
        let heard: Vec<Voice> = p.mix.as_ref().unwrap().rows.iter().filter(|r| !r.mute).filter_map(|r| r.of).collect();
        assert_eq!(
            heard,
            [(0, Part::Vocals), (1, Part::Drums), (1, Part::Bass), (1, Part::Other)]
                .map(|(song, part)| Voice { song, part })
        );
    }
}
