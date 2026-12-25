//! Click for one tap, drag along the lane to fill it at the snap.

use super::{Proposal, Scene, Tool, count};
use djc_core::{Chart, Note, NoteKind};
use djc_edit::notes::{self, Refused};

pub struct Tap;

impl Tool for Tap {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let lane = s.from.lane?;
        let (a, b) = s.ends();
        // Counted from the start of the drag, which may be off the grid.
        let step = s.to.grid.step;
        let first = s.from.tick() - (s.from.tick() - a) / step * step;
        let taps: Vec<Note> =
            (0..=(b - first) / step).map(|i| Note { tick: first + i * step, lane, kind: NoteKind::Tap }).collect();
        let (edit, refused) = notes::place_all(s.chart, &taps);
        // Skip places that are occupied.
        let change = match refused {
            Some((_, why)) if edit.items.is_empty() => {
                Err(Refused { why, tried: Chart { notes: taps, ..Default::default() } })
            }
            _ => Ok(edit),
        };
        let words = change
            .as_ref()
            .ok()
            .filter(|e| e.items.len() > 1)
            .map_or(String::new(), |e| count(e.items.len() as f64, "tap"));
        Some(Proposal::new("Add taps", words, change))
    }
}
