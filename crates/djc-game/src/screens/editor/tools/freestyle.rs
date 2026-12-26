//! Drag on red for a zone where every tap plays the sample, and beside it for one where the crossfader is free.

use super::{Proposal, Row, Scene, Tool, length, stretch};
use djc_core::{Lane, NoteKind, Span};
use djc_edit::notes;

pub struct Freestyle;

impl Tool for Freestyle {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        match (s.from.row, s.from.lane) {
            (Row::Red, Some(Lane::Red)) => stretch(s, "Add freestyle", |len| NoteKind::Freestyle { len }),
            (Row::Green | Row::Blue, Some(_)) | (Row::Fader, _) => {
                let (tick, to) = s.ends();
                let len = (to - tick).max(s.to.grid.step);
                Some(Proposal::new("Add freestyle", length(len), notes::mark_mixing(s.chart, Span { tick, len })))
            }
            _ => None,
        }
    }
}
