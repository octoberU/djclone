//! The highway played by the bot, at any time of the song.

use crate::app::Cx;
use crate::highway::Highway;
use crate::hud::{Hud, SongTag};
use crate::knob::Knob;
use crate::street::{NIGHT, Night};
use djc_core::{Compiled, Difficulty, Event, Input, Lane, NoteKind, Rules, Session, perfect_run};
use djc_ui::{Canvas, Fonts, Stage};
use std::sync::Arc;

pub struct Autoplay {
    chart: Arc<Compiled>,
    rules: Rules,
    /// Score of a perfect run, needed for the stars. `u32::MAX` unless scored.
    full: u32,
    session: Session,
    bot: Vec<Input>,
    next: usize,
    highway: Highway,
    hud: Hud,
    tracks: Vec<(String, String)>,
    at: f64,
    knob: Knob,
    night: Night,
    /// Sparks and light outlast a jump, for loops.
    pub smooth: bool,
}

/// Longer steps count as a jump even while playing. Seconds.
const STEP: f64 = 0.3;

impl Autoplay {
    /// `length` limits the beat marks. `scored` simulates a whole run first, which takes a moment.
    pub fn new(
        chart: Arc<Compiled>,
        difficulty: Difficulty,
        tracks: Vec<(String, String)>,
        length: f64,
        scored: bool,
    ) -> Self {
        let rules = Rules::for_difficulty(difficulty);
        let full = if scored { Session::perfect_score(&chart, &rules) } else { u32::MAX };
        let mut highway = Highway::new(chart.clone());
        highway.beats_to(length + 8.0);
        Self {
            session: Session::joining(chart.clone(), rules.clone(), f64::MIN, full),
            bot: perfect_run(&chart),
            hud: Hud::new(SongTag { tracks: tracks.clone() }),
            tracks,
            next: 0,
            at: f64::MIN,
            knob: Knob::default(),
            night: Night::new(&chart.tempo, chart.end),
            highway,
            chart,
            rules,
            full,
            smooth: false,
        }
    }

    /// Replaces the one shown before without ending its animations.
    pub fn take_over(&mut self, old: Self) {
        self.highway.take_over(old.highway);
        self.smooth = true;
    }

    /// Moves to a song time. While `playing`, everything passed on the way happens as in the game and is returned.
    /// Otherwise it jumps there.
    pub fn go(&mut self, t: f64, dt: f32, playing: bool) -> Vec<Event> {
        let mut events = vec![];
        let step = t - self.at;
        if step != 0.0 && !(playing && (-0.05..STEP).contains(&step)) {
            self.jump(t);
        }
        if playing {
            while let Some(&i) = self.bot.get(self.next).filter(|i| i.time <= t) {
                self.session.input(i);
                self.next += 1;
            }
            self.session.advance(t);
            events.extend(self.session.drain_events());
            for e in &events {
                self.highway.event(e);
                self.hud.event(e);
            }
            self.at = self.at.max(t);
        }
        let ahead = self.bot[self.next..].iter().filter(|_| playing);
        self.highway.arming = crate::rub::arming(ahead, &self.session);
        self.highway.update(dt, &self.session);
        self.hud.update(dt, &self.session);
        events
    }

    fn jump(&mut self, t: f64) {
        // Start before any long note under the playhead, so it is shown being played.
        let from = self
            .chart
            .notes
            .iter()
            .take_while(|n| n.start < t)
            .filter(|n| n.end > t && n.kind != NoteKind::Tap)
            .map(|n| n.start)
            .fold(t, f64::min);
        self.session = Session::joining(self.chart.clone(), self.rules.clone(), from, self.full);
        self.next = self.bot.partition_point(|i| i.time < from);
        // Notes exactly at the playhead stay unhit, or they would not be visible.
        while let Some(&i) = self.bot.get(self.next).filter(|i| i.time < t - 1e-6) {
            self.session.input(i);
            self.next += 1;
        }
        self.session.advance(t);
        self.session.drain_events();
        if self.smooth {
            self.highway.go_on(&self.session)
        } else {
            self.highway.jump(&self.session)
        }
        self.hud = Hud::new(SongTag { tracks: self.tracks.clone() });
        self.hud.flipped = self.highway.flipped;
        self.at = t;
        self.knob = Knob::default();
    }

    /// Call every frame while playing.
    pub fn follow_dial(&mut self, cx: &mut Cx) {
        self.knob.follow(&mut cx.audio, &self.session);
    }

    pub fn session(&self) -> &Session {
        &self.session
    }
    pub fn chart(&self) -> &Compiled {
        &self.chart
    }
    pub fn highway(&self) -> &Highway {
        &self.highway
    }
    pub fn highway_mut(&mut self) -> &mut Highway {
        &mut self.highway
    }

    pub fn face(&mut self, speed: f32, flipped: bool) {
        self.highway.speed = speed;
        self.highway.flipped = flipped;
        self.hud.flipped = flipped;
    }

    /// 1 or 0 per stem. Lanes closed by the crossfader are silent.
    pub fn gains(&self) -> [f32; 4] {
        let mut g = [1.0; 4];
        Lane::ALL.iter().for_each(|&l| g[l.index()] = self.session.lane_audible(l) as u8 as f32);
        g
    }

    /// The street behind the highway, as in the game.
    pub fn backdrop(&self, now: f64) -> Stage {
        self.night.at(now, NIGHT * (1.0 - 0.6 * self.highway.shade()))
    }
    /// The same in the dark and without movement, to work in front of.
    pub fn wall(&self) -> Stage {
        self.night.at(0.0, 0.34)
    }

    pub fn draw(&self, c: &mut Canvas, fonts: &mut Fonts, now: f64) {
        self.highway.draw(c, fonts, &self.session, now, None);
    }
    pub fn draw_hud(&self, c: &mut Canvas, fonts: &mut Fonts, credits: bool) {
        self.hud.draw(c, fonts, credits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::{Chart, Note, PPQ, Phase, TempoMap};

    /// 120 BPM: a tap on beat 2 (1 s), a hold from beat 4 to 8 (2 s to 4 s), a tap on beat 10 (5 s).
    fn auto() -> Autoplay {
        let n = |beat: i32, kind| Note { tick: beat * PPQ, lane: Lane::Green, kind };
        let chart = Chart {
            notes: vec![n(2, NoteKind::Tap), n(4, NoteKind::Hold { len: 4 * PPQ }), n(10, NoteKind::Tap)],
            ..Default::default()
        };
        Autoplay::new(
            Arc::new(chart.compile(&TempoMap::constant(120.0, 0.0)).unwrap()),
            Difficulty::Expert,
            vec![],
            10.0,
            true,
        )
    }

    fn phases(a: &Autoplay) -> [Phase; 3] {
        std::array::from_fn(|i| a.session.note(i).phase)
    }

    #[test]
    fn jumping_shows_what_would_be_there() {
        use Phase::*;
        let mut a = auto();
        for (t, want) in [
            (3.0, [Hit, Active, Pending]),
            (1.0, [Pending; 3]),
            (2.0, [Hit, Pending, Pending]),
            (4.5, [Hit, Hit, Pending]),
            (0.0, [Pending; 3]),
        ] {
            a.go(t, 0.01, false);
            assert_eq!(phases(&a), want, "at {t}");
        }
    }

    #[test]
    fn playing_on_from_a_jump_misses_nothing() {
        let mut a = auto();
        a.go(0.9, 0.0, false);
        let heard: Vec<Event> = (0..500).flat_map(|i| a.go(0.9 + i as f64 / 100.0, 0.01, true)).collect();
        assert_eq!(heard.iter().filter(|e| matches!(e, Event::NoteHit { .. })).count(), 3);
        assert_eq!(
            heard.iter().filter(|e| matches!(e, Event::Star { .. })).count(),
            5,
            "stars are reported, to be seen"
        );
        assert_eq!(phases(&a), [Phase::Hit; 3]);
        assert_eq!(a.session.streak(), 3);
        assert!(a.session.finished());
    }
}
