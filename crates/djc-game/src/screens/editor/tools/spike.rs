//! Click a side to flick the fader there and back. Drag for one at every line of the beat snap.

use super::{Phase, Proposal, Row, Scene, Tool, count};
use djc_core::Tick;
use djc_edit::notes;

pub struct Spike;

impl Tool for Spike {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let pos = s.options.side.unwrap_or(s.from.side);
        let (a, b) = s.ends();
        let step = s.to.grid.step;
        let more = if s.phase == Phase::Drag { (b - a) / step } else { 0 };
        // Dragged backwards, the first press stays on its line.
        let first = if s.to.tick() < s.from.tick() { b - more * step } else { a };
        let ticks: Vec<Tick> = (0..=more).map(|i| first + i * step).collect();
        let edit = notes::spikes(s.chart, &ticks, pos);
        let words = edit.as_ref().map_or(String::new(), |e| count(e.items.len() as f64, "spike"));
        Some(Proposal::new("Add spikes", words, edit))
    }

    fn prefers(&self) -> Row {
        Row::Fader
    }
}
