//! Remembers where each song was left in the editor.

use super::Editor;
use crate::app::Cx;
use djc_core::Difficulty;
use djc_edit::Project;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Place {
    pub difficulty: Difficulty,
    /// Seconds.
    pub at: f64,
}

/// By song folder name. Not stored in the song, since that may be shared.
type Places = BTreeMap<String, Place>;

fn file(cx: &Cx) -> PathBuf {
    cx.root.join("userdata/places.json")
}

fn read(cx: &Cx) -> Places {
    let path = file(cx);
    if !path.exists() {
        return Places::new();
    }
    djc_song::read_json(&path).unwrap_or_else(|e| {
        log::warn!("{e}; songs open at their first notes");
        Places::new()
    })
}

impl Place {
    pub fn of(cx: &Cx, id: &str, project: &Project) -> Self {
        read(cx)
            .remove(id)
            .filter(|p| p.at.is_finite() && project.charts.contains_key(&p.difficulty))
            .unwrap_or_else(|| Self::with_most_work(project))
    }

    /// One bar before the first note of the chart with the most notes. The hardest one wins a tie.
    fn with_most_work(project: &Project) -> Self {
        let tempo = &project.song.tempo;
        let most = project.charts.iter().max_by_key(|(_, s)| s.chart.notes.len());
        let first = most.and_then(|(_, s)| s.chart.notes.iter().map(|n| n.tick).min());
        let at = first.map_or(0.0, |t| tempo.seconds((t - 4 * djc_core::PPQ).max(0)));
        Self { difficulty: most.map_or(Difficulty::Expert, |(&d, _)| d), at: at.max(tempo.offset) }
    }
}

impl Editor {
    pub(super) fn remember_place(&self, cx: &Cx) {
        let mut places = read(cx);
        places.insert(self.doc.id().into(), Place { difficulty: self.difficulty, at: self.transport.at() });
        if let Err(e) = djc_song::write_json(&file(cx), &places) {
            log::warn!("where you were in the song could not be kept: {e}");
        }
    }
}
