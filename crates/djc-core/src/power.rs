//! The power decks of DJ Hero 2, as its texts and settings on the disc describe them.

use crate::Rules;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Power {
    /// Perfect taps earn more.
    TapMaster,
    /// So do scratches.
    ScratchMaster,
    /// Rewinds go back twice as far.
    Rewind,
    /// Euphoria lasts twice as long.
    Euphoria,
    /// The multiplier goes one step higher.
    Multiplier,
    /// The highway is faster, and everything earns more.
    Hyperdeck,
}

impl Power {
    pub const ALL: [Self; 6] =
        [Self::TapMaster, Self::ScratchMaster, Self::Rewind, Self::Euphoria, Self::Multiplier, Self::Hyperdeck];

    /// How much faster notes come. This is only for the eyes.
    pub fn speed(self) -> f32 {
        if self == Self::Hyperdeck { 1.5 } else { 1.0 }
    }
}

impl Rules {
    /// Stars still have to be measured with the rules from before, or a deck would be of no help.
    pub fn powered(self, power: Option<Power>) -> Self {
        match power {
            None => self,
            Some(Power::TapMaster) => Self { perfect_points: self.perfect_points + 35, ..self },
            Some(Power::ScratchMaster) => {
                Self { scratch_step_points: self.scratch_step_points * 6 / 5, slow_step_points: 12, ..self }
            }
            Some(Power::Rewind) => Self { rewind_beats: self.rewind_beats * 2.0, ..self },
            Some(Power::Euphoria) => Self { euphoria_beats: self.euphoria_beats * 2.0, ..self },
            Some(Power::Multiplier) => Self { max_multiplier: self.max_multiplier + 1, ..self },
            Some(Power::Hyperdeck) => Self { percent: 125, ..self },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Chart, Input, Lane, Note, NoteKind, PPQ, ScratchDir, Session, TempoMap, perfect_run};
    use std::sync::Arc;

    /// 60 taps and then two scratches, at 120 BPM.
    fn session(power: Option<Power>) -> Session {
        let tap = |i: i32| Note { tick: (i + 4) * PPQ, lane: Lane::ALL[i as usize % 3], kind: NoteKind::Tap };
        let scratch = |i: i32| Note {
            tick: (66 + i * 3) * PPQ,
            lane: Lane::Green,
            kind: NoteKind::Scratch { len: 2 * PPQ, step: PPQ / 2, dir: ScratchDir::Up },
        };
        let chart = Chart { notes: (0..60).map(tap).chain((0..2).map(scratch)).collect(), ..Default::default() };
        let chart = Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap());
        Session::with_power(chart, Rules::default(), power)
    }

    fn score(power: Option<Power>) -> u32 {
        let mut s = session(power);
        for i in perfect_run(&s.chart.clone()) {
            s.input(i);
        }
        s.advance(s.chart.end + 2.0);
        assert_eq!(s.stats().notes_hit, 62);
        s.score()
    }

    #[test]
    fn decks_for_points_earn_more() {
        let plain = score(None);
        // 35 more for each tap and for the first press of each scratch: 8 at 1x, 2x and 3x each, and 38 at 4x.
        assert_eq!(score(Some(Power::TapMaster)), plain + 35 * (8 + 16 + 24 + 38 * 4));
        assert_eq!(score(Some(Power::Hyperdeck)), plain * 5 / 4);
        assert!(score(Some(Power::ScratchMaster)) > plain);
        // 31 of the notes are above the usual limit.
        assert!(score(Some(Power::Multiplier)) > plain + 31 * 105);
        assert_eq!((score(Some(Power::Rewind)), score(Some(Power::Euphoria))), (plain, plain));
    }

    #[test]
    fn stars_are_measured_without_the_deck() {
        for power in Power::ALL {
            assert_eq!(session(Some(power)).max_score, session(None).max_score, "{power:?}");
        }
    }

    #[test]
    fn a_rewind_goes_back_twice_as_far() {
        let landed = |power| {
            let mut s = session(power);
            for i in perfect_run(&s.chart.clone()).into_iter().filter(|i| i.time < 29.9) {
                s.input(i);
            }
            s.input(Input { time: 30.0, action: Action::Rewind });
            s.time()
        };
        assert!((landed(None) - 26.0).abs() < 1e-6);
        assert!((landed(Some(Power::Rewind)) - 22.0).abs() < 1e-6);
    }
}
