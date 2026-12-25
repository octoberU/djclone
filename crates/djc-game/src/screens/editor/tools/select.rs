//! Click or box to select, drag to move, drag an end to resize.

use super::{Aim, Phase, Proposal, Row, Scene, Tool, find, in_row, length};
use djc_core::Tick;
use djc_edit::notes::{self, Item};

pub struct Select;

impl Tool for Select {
    fn propose(&self, s: &Scene) -> Option<Proposal> {
        let hit = find(s.chart, &s.from, Row::Green);
        let end = hit.and_then(|i| end_at(s, i));
        let touching = hit.map(|i| (i, end.is_some()));
        let mut p = match (s.phase, hit, end) {
            (Phase::Hover, Some(_), _) => Proposal::none("", ""),
            (Phase::Hover, None, _) => return None,
            (Phase::Press, _, _) => Proposal { select: self.clicked(s, hit), ..Proposal::none("", "") },
            (Phase::Drag, Some(i), Some(start)) => self.resize(s, i, start),
            (Phase::Drag, Some(i), None) => self.shift(s, i),
            (Phase::Drag, None, _) => {
                let boxed = inside(s);
                let words = format!("{} selected", boxed.len());
                let kept = s.selection.iter().filter(|i| s.adding && !boxed.contains(i)).copied();
                Proposal {
                    select: Some(kept.chain(boxed.iter().copied()).collect()),
                    frame: Some((s.from, s.to)),
                    ..Proposal::none("", words)
                }
            }
        };
        // Items being dragged are drawn at their new place only.
        if !matches!(p.change, Ok(None)) {
            return Some(p);
        }
        p.touching = touching;
        Some(p)
    }
}

impl Select {
    fn clicked(&self, s: &Scene, hit: Option<Item>) -> Option<Vec<Item>> {
        match (hit, s.adding) {
            (Some(i), true) if s.selection.contains(&i) => {
                Some(s.selection.iter().copied().filter(|o| *o != i).collect())
            }
            (Some(i), true) => Some(s.selection.iter().copied().chain([i]).collect()),
            (Some(i), false) => Some(vec![i]),
            (None, true) => None,
            (None, false) => Some(vec![]),
        }
    }

    fn shift(&self, s: &Scene, i: Item) -> Proposal {
        // Dragging an unselected item moves only that one.
        let items = if s.selection.contains(&i) { s.selection.to_vec() } else { vec![i] };
        let Some((at, _)) = notes::extent(s.chart, i) else { return Proposal::none("", "") };
        let by = s.to.grid.snap(at as f64 + s.to.exact - s.from.exact) - at;
        let lanes = match i {
            Item::Note(_, lane) => {
                s.to.row.clamp(Row::Green, Row::Blue).lane().map_or(0, |l| l.index() as i32) - lane.index() as i32
            }
            _ => 0,
        };
        let words =
            if by == 0 { String::new() } else { format!("{}{}", if by > 0 { "+" } else { "-" }, length(by.abs())) };
        self.edit("Move", words, notes::shift(s.chart, &items, by, lanes))
    }

    fn resize(&self, s: &Scene, i: Item, start: bool) -> Proposal {
        let Some((a, b)) = notes::extent(s.chart, i) else { return Proposal::none("", "") };
        // At least one step long, or as long as it already was.
        let step = s.to.grid.step.min(b - a);
        let to: Tick = if start { s.to.tick().min(b - step) } else { s.to.tick().max(a + step) };
        let change = notes::resize(s.chart, i, start, to);
        let words = change
            .as_ref()
            .ok()
            .and_then(|e| notes::extent(&e.chart, *e.items.first()?))
            .map_or(String::new(), |(a, b)| length(b - a));
        self.edit("Change length", words, change)
    }

    fn edit(&self, what: &'static str, words: String, change: Result<notes::Edit, notes::Refused>) -> Proposal {
        let select = change.as_ref().ok().map(|e| e.items.clone());
        Proposal { select, ..Proposal::new(what, words, change) }
    }
}

/// Which end was grabbed, true for the start. Only phrases have a start handle; notes are moved by theirs.
fn end_at(s: &Scene, i: Item) -> Option<bool> {
    let (a, b) = notes::extent(s.chart, i)?;
    let (a, b, at) = (a as f64, b as f64, s.from.exact);
    // Leave the middle third for moving.
    let reach = s.from.reach.min((b - a) / 3.0);
    if b > a && at >= b - reach {
        Some(false)
    } else if matches!(i, Item::Phrase(..)) && at <= a + reach {
        Some(true)
    } else {
        None
    }
}

/// Everything touched by the box. The highway only shows notes, so only those there.
fn inside(s: &Scene) -> Vec<Item> {
    let (a, b): (&Aim, &Aim) = (&s.from, &s.to);
    let (rows, ticks) = ((a.row.min(b.row), a.row.max(b.row)), (a.exact.min(b.exact), a.exact.max(b.exact)));
    let rows = Row::ALL.into_iter().filter(|r| (rows.0..=rows.1).contains(r));
    rows.flat_map(|r| in_row(s.chart, r))
        .filter(|&(_, from, to)| from as f64 <= ticks.1 && to as f64 >= ticks.0)
        .map(|e| e.0)
        .collect()
}
