//! A click makes one stroke, a drag as many as fit.

use super::{Proposal, Scene, Tool, count, length};
use djc_core::{Note, NoteKind};
use djc_edit::notes;

pub struct Scratch;

impl Tool for Scratch {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        if s.options.long {
            let (a, b) = s.ends();
            let len = (b - a).max(s.to.grid.step);
            let kind = NoteKind::SlowScratch { len, dir: s.options.dir };
            let change = notes::place(s.chart, Note { tick: a, lane: s.from.lane?, kind });
            return Some(Proposal::new("Add scratch", length(len), change));
        }
        let step = s.options.step();
        let dragged = s.to.tick() - s.from.tick();
        let more = (dragged.abs() + step / 2) / step;
        // Dragged backwards, the stroke under the first press is the last one.
        let tick = (s.from.tick() - if dragged < 0 { more * step } else { 0 }).max(0);
        let kind = NoteKind::Scratch { len: (more + 1) * step, step, dir: s.options.dir };
        Some(Proposal::new(
            "Add scratch",
            count((more + 1) as f64, "stroke"),
            notes::place(s.chart, Note { tick, lane: s.from.lane?, kind }),
        ))
    }
}
