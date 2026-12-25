use super::{Proposal, Scene, Tool, stretch};
use djc_core::NoteKind;

pub struct Hold;

impl Tool for Hold {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        stretch(s, "Add hold", |len| NoteKind::Hold { len })
    }
}
