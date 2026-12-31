//! The highway without sound, with one note after another to press by eye.

use crate::highway::Highway;
use crate::settings::Settings;
use crate::street::{NIGHT, Night};
use djc_core::{Action, Chart, Compiled, Difficulty, Input, Lane, Note, NoteKind, PPQ, Rules, Session, TempoMap};
use djc_ui::{Canvas, Fonts};
use std::sync::Arc;

const BPM: f64 = 100.0;
const NOTES: i32 = 200;
/// Seconds before the first note.
const LEAD: f64 = 3.0;
/// Presses further from a note than this are not meant for it.
const REACH: f64 = 0.4;

pub struct Falling {
    /// System time of the start.
    start: f64,
    view: f64,
    chart: Arc<Compiled>,
    session: Session,
    highway: Highway,
    night: Night,
    /// The last note pressed.
    last: Option<usize>,
}

impl Falling {
    pub fn new(settings: &Settings, start: f64) -> Self {
        let note = |i| Note { tick: 2 * PPQ * i, lane: Lane::Green, kind: NoteKind::Tap };
        let chart = Chart { notes: (0..NOTES).map(note).collect(), ..Default::default() };
        let chart = Arc::new(chart.compile(&TempoMap::constant(BPM, LEAD)).expect("evenly spaced taps are valid"));
        let mut highway = Highway::new(chart.clone());
        highway.speed = settings.lane_speed;
        highway.flipped = settings.input.flipped;
        Self {
            start,
            view: 0.0,
            session: Session::new(chart.clone(), Rules::for_difficulty(Difficulty::Easy)),
            night: Night::new(&chart.tempo, chart.end),
            highway,
            chart,
            last: None,
        }
    }

    pub fn over(&self) -> bool {
        self.view > self.chart.end + REACH
    }

    /// Seconds from the closest note to a press at a system time. Counts once for each note.
    pub fn press(&mut self, host: f64) -> Option<f64> {
        let t = host - self.start;
        let error = |i: usize| t - self.chart.notes[i].start;
        let i = (0..self.chart.notes.len()).min_by(|&a, &b| error(a).abs().total_cmp(&error(b).abs()))?;
        let error = error(i);
        if error.abs() > REACH || self.last.is_some_and(|l| l >= i) {
            return None;
        }
        self.last = Some(i);
        // Always a perfect hit, so that nothing on screen says how early or late it was.
        self.session.input(Input { time: self.chart.notes[i].start, action: Action::Down(Lane::Green) });
        Some(error)
    }

    pub fn release(&mut self) {
        self.session.input(Input { time: self.session.time(), action: Action::Up(Lane::Green) });
    }

    /// `frame` is how long the picture takes to the screen, as gameplay assumes it. Both delays are left out, because
    /// the one of the screen is what gets measured.
    pub fn update(&mut self, host: f64, frame: f32, dt: f32) {
        self.view = host - self.start + frame.min(0.03) as f64;
        // Late presses still have to find their note.
        self.session.advance(host - self.start - REACH);
        for e in self.session.drain_events().collect::<Vec<_>>() {
            self.highway.event(&e);
        }
        self.highway.update(dt, &self.session);
    }

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, backdrop: bool) {
        if backdrop {
            c.stage = Some(self.night.at(self.view, NIGHT));
        }
        self.highway.draw(c, fonts, &self.session, self.view, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::Event;

    #[test]
    fn every_press_is_measured_once_and_looks_perfect() {
        let mut f = Falling::new(&Settings::default(), 50.0);
        assert_eq!(f.press(50.5), None, "nothing is near yet");
        for (i, late) in [0.12, -0.09, 0.30, 0.0, 0.05].into_iter().enumerate() {
            let at = 50.0 + LEAD + i as f64 * 1.2 + late;
            // Not through `update`, which takes the events.
            f.session.advance(at - 50.0 - REACH);
            let error = f.press(at).expect("a note is near");
            assert!((error - late).abs() < 1e-9);
            assert_eq!(f.press(at + 0.05), None, "the same note again");
            f.release();
            let events: Vec<_> = f.session.drain_events().collect();
            assert!(events.iter().any(|e| matches!(e, Event::NoteHit { error, .. } if error.abs() < 1e-9)));
            assert!(!events.iter().any(|e| matches!(e, Event::NoteMissed { .. } | Event::Stray { .. })));
        }
    }
}
