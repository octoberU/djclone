use super::{Aim, Proposal, Scene, Tool, stretch};
use djc_core::{Lane, NoteKind};

pub struct Freestyle;

impl Tool for Freestyle {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        // Only red has samples, so any lane will do.
        let red = |a: Aim| Aim { lane: a.lane.and(Some(Lane::Red)), ..a };
        stretch(&Scene { from: red(s.from), to: red(s.to), ..*s }, "Add freestyle", |len| NoteKind::Freestyle { len })
    }
}
