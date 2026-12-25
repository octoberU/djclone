//! Click a side to move the fader there from that point on. Drag to come back at the end.

use super::{Phase, Proposal, Row, Scene, Tool, count};
use djc_core::FaderPos;
use djc_edit::notes;

pub struct Crossfade;

impl Tool for Crossfade {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let pos = s.options.side.unwrap_or(s.from.side);
        let (a, b) = s.ends();
        let edit = notes::fade(s.chart, a, (s.phase == Phase::Drag && b > a).then_some(b), pos);
        if edit.chart == *s.chart {
            return Some(Proposal::none("Move the crossfader", "Already there"));
        }
        let heard = match pos {
            FaderPos::Left => "Green only",
            FaderPos::Center => "Green and blue",
            FaderPos::Right => "Blue only",
        };
        let words = match notes::newly_silent(s.chart, &edit.chart) {
            0 => heard.into(),
            n => format!("{heard}, silences {}", count(n as f64, "note")),
        };
        Some(Proposal::new("Move the crossfader", words, Ok(edit)))
    }

    fn prefers(&self) -> Row {
        Row::Fader
    }
}
