use super::{Proposal, Scene, Tool, stretch};
use djc_core::NoteKind;

pub struct FreeScratch;

impl Tool for FreeScratch {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        stretch(s, "Add free scratch", |len| NoteKind::FreeScratch { len })
    }
}
