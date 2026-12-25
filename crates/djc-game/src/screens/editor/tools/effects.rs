//! Drag over the bars where the dial has an effect. Effect and lane come from the options.

use super::{Proposal, Row, Scene, Tool, length};
use djc_core::EffectZone;
use djc_edit::notes;

pub struct Effects;

impl Tool for Effects {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let span = s.bars();
        let (lane, effect) = (s.options.on, s.options.effect);
        let words = format!("{}, {}", effect.name(), length(span.len));
        Some(Proposal::new("Add effects", words, notes::mark_effect(s.chart, EffectZone { span, lane, effect })))
    }

    fn prefers(&self) -> Row {
        Row::Effects
    }
}
