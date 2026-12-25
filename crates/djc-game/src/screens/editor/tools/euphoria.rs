//! Drag over bars. The phrase grows until it cuts no note in two.

use super::{Proposal, Row, Scene, Tool, count};
use djc_edit::notes;

pub struct Euphoria;

impl Tool for Euphoria {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let span = notes::around_notes(s.chart, s.bars());
        let words = count(notes::notes_in(s.chart, span) as f64, "note");
        Some(Proposal::new("Add euphoria", words, notes::mark_euphoria(s.chart, span)))
    }

    fn prefers(&self) -> Row {
        Row::Euphoria
    }
}
