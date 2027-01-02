//! Judging and scoring. Feed [`Input`]s in time order, call [`Session::advance`] every frame, then drain the
//! [`Event`]s. All times are song seconds.

use crate::chart::{Compiled, CompiledFade, CompiledNote, CompiledSpike, Cuts, FaderPos, Lane, NoteKind, ScratchDir};
use crate::effect::Dial;
use crate::power::Power;
use crate::rules::Rules;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub time: f64,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Down(Lane),
    Up(Lane),
    /// Signed platter motion. Only the sign matters to judging.
    Motion(i32),
    Fader(FaderPos),
    Euphoria,
    /// Position of the effects dial. -1 to 1 is a full turn.
    Dial(f32),
    Rewind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// `error` is input time minus note time.
    NoteHit {
        index: usize,
        lane: Lane,
        error: f64,
        points: u32,
    },
    NoteMissed {
        index: usize,
        lane: Lane,
    },
    HoldEnded {
        index: usize,
        lane: Lane,
        completed: bool,
    },
    ScratchStep {
        index: usize,
        lane: Lane,
        step: usize,
        /// The actual platter movement, including on bidirectional scratches.
        dir: ScratchDir,
        points: u32,
    },
    /// A tap in a freestyle. Its sample plays from the start again.
    Freestyle {
        index: usize,
        lane: Lane,
        points: u32,
    },
    FadeHit {
        index: usize,
        pos: FaderPos,
        points: u32,
    },
    FadeMissed {
        index: usize,
    },
    SpikeHit {
        index: usize,
        pos: FaderPos,
        points: u32,
    },
    SpikeMissed {
        index: usize,
    },
    /// A cut that counts where the crossfader is free. Its points come at the end.
    FreeFade {
        index: usize,
        pos: FaderPos,
        points: u32,
    },
    /// The end of such a zone, with the points for all of its cuts.
    Mixed {
        index: usize,
        points: u32,
    },
    /// The crossfader was in the wrong place for too long. The streak stays at zero until it is back.
    MixLost,
    MixFound,
    /// A press with nothing to hit.
    Stray {
        lane: Lane,
    },
    StreakLost {
        streak: u32,
    },
    MultiplierUp {
        multiplier: u32,
    },
    PhraseBroken {
        index: usize,
    },
    EuphoriaEarned {
        bars: u32,
    },
    EuphoriaStarted,
    EuphoriaEnded,
    EffectStarted {
        index: usize,
    },
    /// The dial began to turn, so points are doubled.
    EffectTurned {
        index: usize,
    },
    EffectEnded {
        index: usize,
    },
    RewindReady,
    Rewound {
        from: f64,
        to: f64,
    },
    Star {
        count: u32,
    },
    /// Bonus for a streak from the very first note.
    HotStart {
        points: u32,
    },
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Pending,
    Active,
    Hit,
    Missed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneState {
    /// Nothing hit yet.
    Waiting,
    Playing,
    /// Silent after a miss, until the next hit or [`Rules::recovery`].
    Cut,
}

#[derive(Clone, Debug)]
pub struct NoteState {
    pub phase: Phase,
    pub steps: Vec<bool>,
    pub perfect: bool,
    /// The first press of a scratch was scored already.
    pressed: bool,
    scored_to: f64,
    /// Fraction of a point left over from the last slice, so the score does not depend on the frame rate.
    carry: f64,
}

#[derive(Clone, Debug, Default)]
struct Phrase {
    total: u32,
    done: u32,
    broken: bool,
    awarded: bool,
}

/// What the player has collected in a zone with a free crossfader.
#[derive(Clone, Copy, Debug, Default)]
struct Pot {
    points: u32,
    /// Tick of the last cut that counted.
    last: Option<f64>,
    paid: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub score: u32,
    pub notes_hit: u32,
    pub notes_total: u32,
    /// Spikes are crossfades too.
    pub fades_hit: u32,
    pub fades_total: u32,
    pub perfects: u32,
    pub best_streak: u32,
    pub stars: u32,
    /// Mean tap error in seconds. Positive is late.
    pub mean_error: f64,
}

/// What was hit in one part of a song, for the checkpoints of a battle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub hit: u32,
    /// Judged so far, hit or not.
    pub judged: u32,
    pub total: u32,
    pub perfects: u32,
}

impl Tally {
    /// Of what has been judged so far.
    pub fn percent(&self) -> f32 {
        if self.judged == 0 { 0.0 } else { self.hit as f32 * 100.0 / self.judged as f32 }
    }
}

/// The things in a freestyle section that only one player of a battle can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freestyle {
    Sampler,
    Fader,
    Scratch,
}

impl Stats {
    pub fn percent(&self) -> f32 {
        let total = self.notes_total + self.fades_total;
        if total == 0 { 0.0 } else { (self.notes_hit + self.fades_hit) as f32 * 100.0 / total as f32 }
    }
    pub fn full_combo(&self) -> bool {
        self.notes_total + self.fades_total > 0
            && self.notes_hit == self.notes_total
            && self.fades_hit == self.fades_total
    }
}

pub struct Session {
    pub chart: Arc<Compiled>,
    pub rules: Rules,
    time: f64,
    notes: Vec<NoteState>,
    fades: Vec<Phase>,
    spikes: Vec<Phase>,
    pots: Vec<Pot>,
    phrases: Vec<Phrase>,
    held: [bool; 3],
    fader: FaderPos,
    /// Position before the last move, and when it moved.
    fader_before: FaderPos,
    fader_moved: f64,
    /// Since when the crossfader is in the wrong place.
    wrong_since: Option<f64>,
    mix_lost: bool,
    last_motion: f64,
    /// Direction of the current stroke. 0 at rest.
    stroke: i32,
    /// The same, but a slow turn also reads as a rest again and again, which does not end it.
    way: i32,
    /// Lanes on which the current stroke has scored. It does so only once.
    spent: [bool; 3],
    /// When the lane was cut by a miss.
    lane_cut: [Option<f64>; 3],
    lane_started: [bool; 3],
    score: u32,
    /// Hundredths of a point that are left over from the bonus of a deck.
    rest: u32,
    streak: u32,
    best_streak: u32,
    /// No mistake yet, for the hot start.
    clean: bool,
    /// Like [`NoteState::carry`], for the crossfader and dial points.
    carry: f64,
    bars: u32,
    euphoria_end_beat: Option<f64>,
    dial: Dial,
    rewinds: u32,
    double_until: f64,
    /// Where the last rewind led to.
    landed: f64,
    /// Freestyle sections that the other player of a battle has taken, by index of the note or zone.
    taken: Vec<(Freestyle, usize)>,
    errors: Vec<f64>,
    pub(crate) max_score: u32,
    stars: u32,
    finished: bool,
    events: Vec<Event>,
}

const EPS: f64 = 1e-6;
/// Motion after a pause this long is a new stroke. Seconds.
const STROKE_GAP: f64 = 0.04;
/// Milliseconds judged at once. Slices end at multiples of this, so the result does not depend on the frame rate.
pub(crate) const SLICE_MS: i32 = 5;
/// Ticks between two cuts that both count: a sixteenth, played a little unevenly.
const CUT_GAP: f64 = crate::PPQ as f64 * 0.19;
const MAX_SLICE: f64 = SLICE_MS as f64 / 1000.0;

/// The next end of a slice.
pub(crate) fn grid_after(t: f64) -> f64 {
    ((t / MAX_SLICE + 1e-6).floor() + 1.0) * SLICE_MS as f64 / 1000.0
}

impl Session {
    pub fn new(chart: Arc<Compiled>, rules: Rules) -> Self {
        let max_score = Self::perfect_score(&chart, &rules);
        Self::with_max(chart, rules, max_score)
    }

    /// With a power deck.
    pub fn with_power(chart: Arc<Compiled>, rules: Rules, power: Option<Power>) -> Self {
        let max_score = Self::perfect_score(&chart, &rules);
        Self::with_max(chart, rules.powered(power), max_score)
    }

    fn with_max(chart: Arc<Compiled>, rules: Rules, max_score: u32) -> Self {
        let mut phrases = vec![Phrase::default(); chart.euphoria.len()];
        for p in chart
            .notes
            .iter()
            .map(|n| n.phrase)
            .chain(chart.fader.iter().map(|f| f.phrase))
            .chain(chart.spikes.iter().map(|s| s.phrase))
            .flatten()
        {
            phrases[p].total += 1;
        }
        let notes = chart
            .notes
            .iter()
            .map(|n| NoteState {
                phase: Phase::Pending,
                steps: vec![false; n.steps.len().saturating_sub(1)],
                perfect: false,
                pressed: false,
                scored_to: n.start,
                carry: 0.0,
            })
            .collect();
        Self {
            time: f64::NEG_INFINITY,
            fades: vec![Phase::Pending; chart.fader.len()],
            spikes: vec![Phase::Pending; chart.spikes.len()],
            pots: vec![Pot::default(); chart.free_fader.len()],
            notes,
            phrases,
            held: [false; 3],
            fader: FaderPos::Center,
            fader_before: FaderPos::Center,
            fader_moved: f64::NEG_INFINITY,
            wrong_since: None,
            mix_lost: false,
            last_motion: f64::NEG_INFINITY,
            stroke: 0,
            way: 0,
            spent: [false; 3],
            lane_cut: [None; 3],
            lane_started: [false; 3],
            score: 0,
            rest: 0,
            streak: 0,
            best_streak: 0,
            clean: true,
            carry: 0.0,
            bars: 0,
            euphoria_end_beat: None,
            dial: Dial::default(),
            rewinds: 0,
            double_until: f64::NEG_INFINITY,
            landed: f64::NEG_INFINITY,
            taken: vec![],
            errors: vec![],
            max_score,
            stars: 0,
            finished: false,
            events: vec![],
            chart,
            rules,
        }
    }

    /// Starts part-way. Everything earlier counts as hit, but gives no points.
    /// `full` is [`Self::perfect_score`], which is too slow to compute on every jump.
    pub fn joining(chart: Arc<Compiled>, rules: Rules, at: f64, full: u32) -> Self {
        let mut s = Self::with_max(chart.clone(), rules, full);
        let over = |n: &CompiledNote| n.start < at && !(n.kind.is_free() && n.end > at);
        for (n, state) in chart.notes.iter().zip(&mut s.notes).filter(|(n, _)| over(n)) {
            state.phase = Phase::Hit;
            state.steps.fill(true);
            s.lane_started[n.lane.index()] = true;
            s.clean = false;
            n.phrase.inspect(|&p| s.phrases[p].done += 1);
        }
        for (f, state) in chart.fader.iter().zip(&mut s.fades).filter(|(f, _)| f.time < at) {
            *state = Phase::Hit;
            f.phrase.inspect(|&p| s.phrases[p].done += 1);
        }
        for (f, state) in chart.spikes.iter().zip(&mut s.spikes).filter(|(f, _)| f.time < at) {
            *state = Phase::Hit;
            f.phrase.inspect(|&p| s.phrases[p].done += 1);
        }
        s.phrases.iter_mut().for_each(|p| p.awarded = p.total > 0 && p.done >= p.total);
        chart.free_fader.iter().zip(&mut s.pots).for_each(|(z, pot)| pot.paid = z.1 <= at);
        s.fader = chart.fader_at(at - EPS);
        s.time = at;
        s
    }

    /// Score of a flawless run without euphoria, effects or rewinds. Plays the whole song, so it is slow.
    pub fn perfect_score(chart: &Arc<Compiled>, rules: &Rules) -> u32 {
        // Nobody has to do anything in a freestyle.
        let rules = Rules { freestyle_points: 0, free_fade_points: 0, ..rules.clone() };
        let mut s = Self::with_max(chart.clone(), rules, u32::MAX);
        for i in crate::bot::perfect_run(chart).into_iter().filter(|i| !matches!(i.action, Action::Dial(_))) {
            s.input(i);
        }
        s.advance(chart.end + 2.0);
        s.score
    }

    pub fn time(&self) -> f64 {
        self.time
    }
    pub fn score(&self) -> u32 {
        self.score
    }
    pub fn streak(&self) -> u32 {
        self.streak
    }
    pub fn bars(&self) -> u32 {
        self.bars
    }
    pub fn rewinds(&self) -> u32 {
        self.rewinds
    }
    pub fn held(&self, lane: Lane) -> bool {
        self.held[lane.index()]
    }
    pub fn fader(&self) -> FaderPos {
        self.fader
    }
    /// Index of the zone where the player mixes freely now.
    pub fn free_fader(&self) -> Option<usize> {
        self.chart.free_at(self.time)
    }
    /// Euphoria moves the crossfader by itself, except where it is free.
    fn automatic(&self) -> bool {
        self.euphoria_active() && self.free_fader().is_none()
    }
    /// Where the crossfader is shown, and heard unless the game plays a crossfade itself.
    pub fn mix(&self) -> FaderPos {
        if self.automatic() { self.chart.mix_at(self.time) } else { self.fader }
    }
    fn heard(&self) -> FaderPos {
        let auto = self.chart.auto_at(self.time).filter(|_| self.free_fader().is_none());
        auto.or_else(|| self.on_time().then(|| self.chart.mix_at(self.time))).unwrap_or_else(|| self.mix())
    }
    /// Crossfades and spikes sound as written, a little before or after the hand makes them. So it is in the original: in
    /// recordings of DJ Hero 2 they are all within 2 ms of the chart. Only a hand that is wrong is heard itself.
    fn on_time(&self) -> bool {
        if self.free_fader().is_some() || self.mix_lost {
            return false;
        }
        let (t, c) = (self.time, &self.chart);
        let now = c.spikes.partition_point(|s| s.time <= t).checked_sub(1);
        if let Some(i) = now.filter(|&i| t < c.spikes[i].until) {
            return self.kept_up(i);
        }
        if self.fader == c.fader_at(t) || self.over_for(t).any(|i| self.kept_up(i)) {
            return true;
        }
        // Late for the last crossfade, or early for the next one.
        let next = c.fader.partition_point(|f| f.time <= t);
        next.checked_sub(1).is_some_and(|i| t <= self.fade_window(i).1 && self.follows(i))
            || next < c.fader.len() && t >= self.fade_window(next).0 && self.follows(next)
    }
    /// The hand is on its way along a crossfade that was made or can still be. If it left long before, that was heard
    /// already, and going back for a moment would only stutter.
    fn follows(&self, i: usize) -> bool {
        let fade = self.chart.fader[i];
        let (a, b) = (self.chart.fader_at(fade.time - EPS) as i32, fade.pos as i32);
        let between = (a.min(b)..=a.max(b)).contains(&(self.fader as i32));
        let left = self.fader as i32 == a || self.fader_moved >= self.fade_window(i).0;
        fade.judged() && self.fades[i] != Phase::Missed && !self.idle(i) && between && left
    }
    /// The crossfade before this one was missed, and the crossfader has not moved since.
    fn idle(&self, i: usize) -> bool {
        i > 0 && self.fades[i - 1] == Phase::Missed && self.fader_moved < self.fade_window(i - 1).0
    }
    /// A spike was made, or can still be, and the one before it was not missed.
    fn kept_up(&self, i: usize) -> bool {
        match self.spikes[i] {
            Phase::Missed => false,
            Phase::Pending => !self.chart.spikes[i].free && (i == 0 || self.spikes[i - 1] != Phase::Missed),
            _ => !self.chart.spikes[i].free,
        }
    }
    /// What is heard from now on, if that is what the chart says. Otherwise it is up to [`Self::lane_audible`].
    pub fn cuts(&self) -> Option<Cuts> {
        const AHEAD: f64 = 0.3;
        let (t, c) = (self.time, &self.chart);
        if self.free_fader().is_some() || !t.is_finite() {
            return None;
        }
        if self.automatic() {
            return Some(c.cuts(t, t + AHEAD));
        }
        if c.auto_at(t).is_none() && !self.on_time() {
            return None;
        }
        // Up to where it depends on the hand again.
        let fade = c.fader.partition_point(|f| f.time <= t);
        let own = |(i, f): &(usize, &CompiledFade)| f.free || f.judged() && self.idle(*i);
        let fade = c.fader.iter().enumerate().skip(fade).take_while(|(_, f)| f.time < t + AHEAD).find(own);
        let spike = c.spikes.partition_point(|s| s.time <= t);
        let spike = c.spikes.get(spike).filter(|_| !self.kept_up(spike)).map(|s| s.time);
        let zone = c.free_fader.iter().map(|z| z.0).find(|&z| z > t);
        let stops = [fade.map(|(_, f)| f.time), spike, zone];
        Some(c.cuts(t, stops.into_iter().flatten().fold(t + AHEAD, f64::min)))
    }
    pub fn note(&self, index: usize) -> &NoteState {
        &self.notes[index]
    }
    pub fn fade(&self, index: usize) -> Phase {
        self.fades[index]
    }
    pub fn spike(&self, index: usize) -> Phase {
        self.spikes[index]
    }
    pub fn phrase_alive(&self, index: usize) -> bool {
        self.phrases.get(index).is_some_and(|p| !p.broken && !p.awarded)
    }
    pub fn finished(&self) -> bool {
        self.finished
    }
    pub fn euphoria_active(&self) -> bool {
        self.euphoria_end_beat.is_some()
    }
    /// The points still count double after a rewind.
    pub fn replaying(&self) -> bool {
        self.time < self.double_until
    }
    /// In beats.
    pub fn euphoria_left(&self) -> f64 {
        self.euphoria_end_beat.map_or(0.0, |e| (e - self.chart.tempo.beat(self.time)).max(0.0))
    }
    /// Without euphoria, rewind and dial, as shown on the meter.
    pub fn streak_multiplier(&self) -> u32 {
        self.rules.multiplier(self.streak)
    }
    pub fn multiplier(&self) -> u32 {
        self.streak_multiplier()
            * if self.euphoria_active() { 2 } else { 1 }
            * if self.replaying() { 2 } else { 1 }
            * if self.effect_turned() { 2 } else { 1 }
    }
    /// The current effect zone and how far the dial is turned in it, -1 to 1.
    pub fn effect(&self) -> Option<(usize, f32)> {
        self.dial.zone.map(|z| (z, self.dial.amount))
    }
    /// The dial is turning in an effect zone, which doubles the points.
    pub fn effect_turned(&self) -> bool {
        self.dial.zone.is_some() && self.time <= self.dial.until
    }
    /// Not cut by a miss or by the crossfader.
    pub fn lane_audible(&self, lane: Lane) -> bool {
        self.lane_cut[lane.index()].is_none() && self.heard().lane_audible(lane)
    }
    /// Not cut by a miss.
    pub fn lane_kept(&self, lane: Lane) -> bool {
        self.lane_cut[lane.index()].is_none()
    }
    pub fn lane_state(&self, lane: Lane) -> LaneState {
        match (self.lane_cut[lane.index()].is_some(), self.lane_started[lane.index()]) {
            (true, _) => LaneState::Cut,
            (_, true) => LaneState::Playing,
            _ => LaneState::Waiting,
        }
    }
    /// The crossfader was wrong for too long. Nothing builds the streak until it is back.
    pub fn mix_lost(&self) -> bool {
        self.mix_lost
    }
    pub fn spinning(&self) -> bool {
        self.time - self.last_motion < 0.08
    }
    /// Current movement for continuous scratch effects. A stop report ends the spray.
    pub fn platter_direction(&self) -> Option<ScratchDir> {
        if !self.spinning() || self.stroke == 0 {
            return None;
        }
        Some(if self.stroke > 0 { ScratchDir::Up } else { ScratchDir::Down })
    }
    /// The player's crossfader has the lane somewhere else than the chart, or cuts it, so it cannot be played. Around a
    /// crossfade both sides are fine for as long as it can still be made.
    pub fn off_lane(&self, lane: Lane) -> bool {
        self.astray(lane, self.time)
    }
    fn astray(&self, lane: Lane, t: f64) -> bool {
        let fits = |wanted: FaderPos| {
            let away = |pos| matches!((lane, pos), (Lane::Green, FaderPos::Left) | (Lane::Blue, FaderPos::Right));
            away(self.fader) == away(wanted) && (self.fader.lane_audible(lane) || !wanted.lane_audible(lane))
        };
        let wanted = self.chart.fader_at(t);
        if lane == Lane::Red || fits(wanted) || self.euphoria_active() || self.unbound(t) || self.on_a_spike(t) {
            return false;
        }
        let next = self.chart.fader.partition_point(|f| f.time <= t);
        let early = self.chart.fader.get(next).is_some_and(|f| t >= self.fade_window(next).0 && fits(f.pos));
        let late = next.checked_sub(1).is_some_and(|last| {
            t <= self.fade_window(last).1 && fits(self.chart.fader_at(self.chart.fader[last].time - EPS))
        });
        !early && !late
    }
    /// The crossfader may be anywhere: it is free or moved by the game, or was until just now.
    fn unbound(&self, t: f64) -> bool {
        [t, t - self.rules.fade_window]
            .into_iter()
            .any(|t| self.chart.free_at(t).is_some() || self.chart.auto_at(t).is_some() || self.chart.fader_rests(t))
    }
    /// 0 to 5, linear between the thresholds.
    pub fn star_progress(&self) -> f32 {
        let f = self.score as f64 / self.max_score.max(1) as f64;
        let mut lo = 0.0;
        for (i, &hi) in self.rules.stars.iter().enumerate() {
            if f < hi {
                return i as f32 + ((f - lo) / (hi - lo)) as f32;
            }
            lo = hi;
        }
        5.0
    }
    /// 0 to 1 from the last star to the score of a flawless run.
    pub fn beyond_stars(&self) -> f32 {
        let last = self.rules.stars[4];
        let f = self.score as f64 / self.max_score.max(1) as f64;
        ((f - last) / (1.0 - last)).clamp(0.0, 1.0) as f32
    }

    pub fn stats(&self) -> Stats {
        let hit = |p: Phase| matches!(p, Phase::Hit | Phase::Active) as u32;
        let counted = || self.chart.notes.iter().zip(&self.notes).filter(|n| !n.0.kind.is_free());
        let moves = || {
            let fades = self.chart.fader.iter().map(|f| !f.judged()).zip(&self.fades);
            fades.chain(self.chart.spikes.iter().map(|s| s.free).zip(&self.spikes)).filter(|m| !m.0)
        };
        Stats {
            score: self.score,
            notes_hit: counted().map(|n| hit(n.1.phase)).sum(),
            notes_total: counted().count() as u32,
            fades_hit: moves().map(|(_, &p)| hit(p)).sum(),
            fades_total: moves().count() as u32,
            perfects: self.notes.iter().filter(|n| n.perfect).count() as u32,
            best_streak: self.best_streak,
            stars: self.stars,
            mean_error: if self.errors.is_empty() {
                0.0
            } else {
                self.errors.iter().sum::<f64>() / self.errors.len() as f64
            },
        }
    }

    /// Counts what starts in a part of the song. Nothing in a freestyle is counted.
    pub fn tally(&self, from: f64, to: f64) -> Tally {
        let mut tally = Tally::default();
        let mut count = |time: f64, phase: Phase, perfect: bool| {
            if (from..to).contains(&time) {
                tally.total += 1;
                tally.judged += (phase != Phase::Pending) as u32;
                tally.hit += matches!(phase, Phase::Hit | Phase::Active) as u32;
                tally.perfects += perfect as u32;
            }
        };
        let c = &self.chart;
        for (i, (n, s)) in c.notes.iter().zip(&self.notes).enumerate() {
            if !n.kind.is_free() && !self.taken.contains(&(Freestyle::Scratch, i)) {
                count(n.start, s.phase, s.perfect);
            }
        }
        c.fader.iter().zip(&self.fades).filter(|(f, _)| f.judged()).for_each(|(f, &p)| count(f.time, p, false));
        c.spikes.iter().zip(&self.spikes).filter(|(s, _)| !s.free).for_each(|(s, &p)| count(s.time, p, false));
        tally
    }

    /// The other player of a battle was faster, so this section gives no points any more.
    pub fn take(&mut self, what: Freestyle, index: usize) {
        if self.taken.contains(&(what, index)) {
            return;
        }
        self.taken.push((what, index));
        if what == Freestyle::Scratch {
            // Neither a miss nor a hit.
            self.notes[index].phase = Phase::Hit;
        }
    }

    pub fn is_taken(&self, what: Freestyle, index: usize) -> bool {
        self.taken.contains(&(what, index))
    }

    /// For battles, where the players share one rewind.
    pub fn set_rewinds(&mut self, count: u32) {
        self.rewinds = count;
    }

    /// For battles, where the bars show how often a streak can still be banked.
    pub fn set_bars(&mut self, count: u32) {
        self.bars = count;
    }

    /// Ends the streak on purpose and returns its length, for battles in which streaks are banked.
    pub fn bank(&mut self) -> u32 {
        std::mem::take(&mut self.streak)
    }

    pub fn drain_events(&mut self) -> std::vec::Drain<'_, Event> {
        self.events.drain(..)
    }

    /// Inputs older than the current time are judged by their own timestamp.
    pub fn input(&mut self, input: Input) {
        if !input.time.is_finite() {
            return;
        }
        self.advance(input.time);
        let t = input.time;
        match input.action {
            Action::Down(lane) => self.press(lane, t),
            Action::Up(lane) => self.release(lane, t),
            Action::Motion(m) if m != 0 => self.motion(m.signum(), t),
            Action::Motion(_) => self.stroke = 0,
            Action::Fader(pos) => {
                if self.fader != pos {
                    self.fader_before = std::mem::replace(&mut self.fader, pos);
                    self.fader_moved = t;
                    self.cut(t);
                    self.cross_spikes(t);
                }
                self.check_fades(t);
                self.check_mix(t);
            }
            Action::Euphoria => {
                if self.bars > 0 && self.euphoria_end_beat.is_none() {
                    self.euphoria_end_beat =
                        Some(self.chart.tempo.beat(t) + self.bars as f64 * self.rules.euphoria_beats);
                    self.bars = 0;
                    self.events.push(Event::EuphoriaStarted);
                }
            }
            Action::Dial(position) => {
                let before = self.effect_turned();
                self.dial.turn(position, t, self.rules.dial_hold);
                if let (false, true, Some(index)) = (before, self.effect_turned(), self.dial.zone) {
                    self.events.push(Event::EffectTurned { index });
                }
            }
            Action::Rewind => self.rewind(t),
        }
    }

    /// Judges everything up to `t`. Never goes backwards; only a rewind does.
    pub fn advance(&mut self, t: f64) {
        if !t.is_finite() || t <= self.time {
            return;
        }
        if self.time == f64::NEG_INFINITY {
            self.time = t.min(0.0);
        }
        while self.time < t {
            let next = grid_after(self.time).min(t);
            self.step(next);
            self.time = next;
        }
    }

    fn step(&mut self, t: f64) {
        self.check_effect(t);
        self.check_pots(t);
        self.check_spikes(t);
        self.check_fades(t);
        self.check_mix(t);
        self.keep_mixing(t);
        for lane in Lane::ALL {
            if self.lane_cut[lane.index()].is_some_and(|since| t - since >= self.rules.recovery) {
                self.sound(lane);
            }
        }
        for i in 0..self.notes.len() {
            let n = &self.chart.notes[i];
            if n.start - self.rules.tap_window > t {
                break;
            }
            let (start, end, lane, kind) = (n.start, n.end, n.lane, n.kind);
            match (self.notes[i].phase, kind) {
                (Phase::Hit | Phase::Missed, _) => {}
                (_, NoteKind::Freestyle { .. }) => {
                    self.notes[i].phase = match t {
                        t if t >= end => Phase::Hit,
                        t if t >= start => Phase::Active,
                        _ => Phase::Pending,
                    };
                }
                (_, NoteKind::Scratch { .. } | NoteKind::SlowScratch { .. }) => {
                    if t > end + self.rules.scratch_slack {
                        let s = &self.notes[i].steps;
                        let got = s.iter().filter(|&&h| h).count() as f64;
                        if got / s.len().max(1) as f64 >= self.rules.scratch_pass - EPS {
                            self.notes[i].phase = Phase::Hit;
                            self.phrase_item(self.chart.notes[i].phrase, true);
                            self.events.push(Event::HoldEnded { index: i, lane, completed: true });
                        } else {
                            self.resolve_miss(i);
                        }
                    } else {
                        // The button may be let go and pressed again at any time.
                        let on =
                            self.held[lane.index()] && !self.astray(lane, t) && t >= start - self.rules.scratch_slack;
                        self.notes[i].phase = if on { Phase::Active } else { Phase::Pending };
                        if on {
                            self.start_scratch(i, t);
                        }
                    }
                }
                (Phase::Pending, NoteKind::FreeScratch { .. })
                    if t >= start && self.held[lane.index()] && !self.astray(lane, t) =>
                {
                    // Holding the button before it starts counts as an on-time press.
                    self.hit_tap(i, start.max(self.time));
                }
                (Phase::Pending, NoteKind::FreeScratch { .. }) => {
                    // Can be joined until half of it is over.
                    if t > start + self.rules.tap_window.max((end - start) * 0.5) + EPS {
                        self.resolve_miss(i);
                    }
                }
                (Phase::Pending, _) => {
                    if t > start + self.rules.tap_window + EPS {
                        self.resolve_miss(i);
                    }
                }
                (Phase::Active, _) => {
                    if self.astray(lane, t) || !self.held[lane.index()] {
                        self.notes[i].scored_to = t;
                    }
                    self.accrue(i, t.min(end));
                    if t >= end {
                        self.notes[i].phase = Phase::Hit;
                        self.events.push(Event::HoldEnded { index: i, lane, completed: true });
                    }
                }
            }
        }
        if let Some(end) = self.euphoria_end_beat
            && self.chart.tempo.beat(t) >= end
        {
            self.euphoria_end_beat = None;
            self.events.push(Event::EuphoriaEnded);
        }
        if !self.finished && t > self.chart.end + 0.5 {
            self.finished = true;
            self.events.push(Event::Finished);
        }
    }

    fn check_effect(&mut self, t: f64) {
        let zone = self.chart.effect_at(t);
        if zone != self.dial.zone {
            self.events.extend(self.dial.zone.map(|index| Event::EffectEnded { index }));
            self.events.extend(zone.map(|index| Event::EffectStarted { index }));
            // The amount starts at 0 in every zone, wherever the dial was left.
            self.dial.enter(zone);
        }
    }

    fn fade_window(&self, i: usize) -> (f64, f64) {
        let t = self.chart.fader[i].time;
        let (before, after) = self.room(t);
        (t - self.rules.fade_window.min(before), t + self.rules.fade_window.min(after))
    }

    fn spike_window(&self, i: usize) -> (f64, f64) {
        let t = self.chart.spikes[i].time;
        let (mut before, mut after) = self.room(t);
        // From side to side there is no mistaking one for the next, so all the time between them is fine.
        let row = |a: usize, b: usize| {
            let Some((a, b)) = self.chart.spikes.get(a).zip(self.chart.spikes.get(b)) else { return false };
            b.came == a.pos && b.came != b.from && (b.time - a.until).abs() < 1e-6
        };
        if i > 0 && row(i - 1, i) {
            before *= 2.0;
        }
        if row(i, i + 1) {
            after *= 2.0;
        }
        (t - self.rules.spike_window.min(before), t + self.rules.spike_window.min(after))
    }

    /// The crossfader has just moved where it is free. Going on from the middle to the other side is a single cut.
    fn cut(&mut self, t: f64) {
        let Some(index) = self.chart.free_at(t) else { return };
        if self.is_taken(Freestyle::Fader, index) {
            return;
        }
        // Whoever brings a lane in wants to hear it, also after a miss.
        self.switch_on(self.fader_before, self.fader);
        let tick = self.chart.tempo.ticks(t);
        if self.pots[index].last.is_some_and(|last| tick - last < CUT_GAP) {
            return;
        }
        let points = self.rules.free_fade_points * self.multiplier();
        let pot = &mut self.pots[index];
        (pot.points, pot.last) = (pot.points + points, Some(tick));
        self.events.push(Event::FreeFade { index, pos: self.fader, points });
    }

    /// Pays for the zones that are over.
    fn check_pots(&mut self, t: f64) {
        if self.free_fader().is_none() && self.chart.free_at(t).is_some() {
            [Lane::Green, Lane::Blue].into_iter().for_each(|l| self.sound(l));
        }
        for index in 0..self.pots.len() {
            let (start, end) = self.chart.free_fader[index];
            if t < start {
                break;
            }
            if t >= end && !std::mem::replace(&mut self.pots[index].paid, true) {
                let points = self.add(self.pots[index].points);
                self.events.push(Event::Mixed { index, points });
            }
        }
    }

    /// Half the time to the crossfader moves around the one at `t`.
    fn room(&self, t: f64) -> (f64, f64) {
        let (fades, spikes) = (&self.chart.fader, &self.chart.spikes);
        let (f, s) = (fades.partition_point(|f| f.time < t), spikes.partition_point(|s| s.time < t));
        let before = [
            fades[..f].iter().rev().find(|f| f.judged()).map(|f| f.time),
            spikes[..s].iter().rev().find(|s| !s.free).map(|s| s.time),
        ];
        let (f, s) = (fades.partition_point(|f| f.time <= t), spikes.partition_point(|s| s.time <= t));
        let after = [
            fades[f..].iter().find(|f| f.judged()).map(|f| f.time),
            spikes[s..].iter().find(|s| !s.free).map(|s| s.time),
        ];
        let nearest = |times: [Option<f64>; 2]| {
            times.into_iter().flatten().map(|o| (o - t).abs() / 2.0).fold(f64::INFINITY, f64::min)
        };
        (nearest(before), nearest(after))
    }

    /// The crossfader has just moved: it may have got across for a spike.
    fn cross_spikes(&mut self, t: f64) {
        for i in 0..self.spikes.len() {
            let (open, close) = self.spike_window(i);
            if t < open {
                break;
            }
            let CompiledSpike { came, pos, free, .. } = self.chart.spikes[i];
            let across = !free && self.fader.reached(came, pos) && !self.fader_before.reached(came, pos);
            if self.spikes[i] == Phase::Pending && t <= close && across {
                self.hit_spike(i);
                return;
            }
        }
    }

    fn hit_spike(&mut self, i: usize) {
        let CompiledSpike { came, pos, phrase, .. } = self.chart.spikes[i];
        self.spikes[i] = Phase::Hit;
        self.switch_on(came, pos);
        let points = self.award(self.rules.fade_points);
        self.events.push(Event::SpikeHit { index: i, pos, points });
        self.extend_streak();
        self.phrase_item(phrase, true);
    }

    fn check_spikes(&mut self, t: f64) {
        for i in 0..self.spikes.len() {
            if self.spikes[i] != Phase::Pending {
                continue;
            }
            if self.chart.spikes[i].free {
                if t < self.chart.spikes[i].time {
                    break;
                }
                self.spikes[i] = Phase::Hit;
                continue;
            }
            let (open, close) = self.spike_window(i);
            if t < open {
                break;
            }
            if self.euphoria_active() && t >= self.chart.spikes[i].time {
                self.hit_spike(i);
            } else if t > close + MAX_SLICE {
                self.spikes[i] = Phase::Missed;
                self.events.push(Event::SpikeMissed { index: i });
                self.break_streak();
                self.phrase_item(self.chart.spikes[i].phrase, false);
            }
        }
    }

    /// The crossfader is away from where the chart wants it, but for a spike.
    fn on_a_spike(&self, t: f64) -> bool {
        self.over_for(t).next().is_some()
    }

    /// The spikes around `t` that the crossfader is over for.
    fn over_for(&self, t: f64) -> impl Iterator<Item = usize> {
        let (spikes, window) = (&self.chart.spikes, self.rules.spike_window);
        let near = spikes.partition_point(|s| s.until + window < t);
        let around = spikes[near..].iter().take_while(move |s| s.time - window <= t).enumerate();
        around.filter(|(_, s)| self.fader.reached(s.from, s.pos)).map(move |(i, _)| near + i)
    }

    /// Makes a lane heard.
    fn sound(&mut self, lane: Lane) {
        self.lane_cut[lane.index()] = None;
        self.lane_started[lane.index()] = true;
    }

    fn check_fades(&mut self, t: f64) {
        for i in 0..self.fades.len() {
            if self.fades[i] != Phase::Pending {
                continue;
            }
            let fade = self.chart.fader[i];
            if !fade.judged() {
                if t < fade.time {
                    break;
                }
                self.fades[i] = Phase::Hit;
                continue;
            }
            let (open, close) = self.fade_window(i);
            if t < open {
                break;
            }
            let auto = self.euphoria_active() && t >= fade.time;
            // After a missed fade the fader may be right for this one without having moved. That does not count.
            let idle = i > 0 && self.fades[i - 1] == Phase::Missed && self.fader_moved < open;
            if idle && !auto && self.fader == fade.pos {
                if t > close {
                    self.fades[i] = Phase::Missed;
                }
                continue;
            }
            // One slice of grace, in case the window closed between two slices.
            if (self.fader == fade.pos && t <= close + MAX_SLICE) || auto {
                self.fades[i] = Phase::Hit;
                let before = if auto { self.chart.fader_at(fade.time - EPS) } else { self.fader_before };
                self.switch_on(before, fade.pos);
                // Before the award, so that this fade already counts for the streak.
                self.find_mix();
                let points = self.award(self.rules.fade_points);
                self.events.push(Event::FadeHit { index: i, pos: fade.pos, points });
                self.extend_streak();
                self.phrase_item(fade.phrase, true);
            } else if t > close {
                self.fades[i] = Phase::Missed;
                self.events.push(Event::FadeMissed { index: i });
                self.break_streak();
                self.phrase_item(fade.phrase, false);
                if self.fader != self.chart.fader_at(t) {
                    self.lose_mix(t);
                }
            }
        }
    }

    /// A crossfade makes the lanes it brings in audible, even after a miss.
    fn switch_on(&mut self, before: FaderPos, now: FaderPos) {
        for lane in Lane::ALL {
            let own = matches!((lane, now), (Lane::Green, FaderPos::Left) | (Lane::Blue, FaderPos::Right));
            if own || (now.lane_audible(lane) && !before.lane_audible(lane)) {
                self.sound(lane);
            }
        }
    }

    fn find_mix(&mut self) {
        self.wrong_since = None;
        if std::mem::take(&mut self.mix_lost) {
            self.events.push(Event::MixFound);
        }
    }

    /// Loses the mix when the crossfader stays where the chart does not want it.
    fn check_mix(&mut self, t: f64) {
        let wanted = self.chart.fader_at(t);
        // Early for the next fade is fine.
        let next = self.chart.fader.partition_point(|f| f.time <= t);
        let early =
            self.chart.fader.get(next).is_some_and(|f| f.pos == self.fader && f.time - t <= self.rules.fade_window);
        if self.fader == wanted || early || self.unbound(t) || self.euphoria_active() || self.on_a_spike(t) {
            if self.mix_lost && !self.euphoria_active() {
                self.switch_on(self.fader_before, self.fader);
            }
            self.find_mix();
            return;
        }
        let since = *self.wrong_since.get_or_insert(t);
        if t - since > self.rules.fade_window {
            self.lose_mix(t);
        }
    }

    /// Points for the crossfader and the dial, from the current time to `t`.
    fn keep_mixing(&mut self, t: f64) {
        let wanted = self.chart.fader_at(t);
        let fader = if self.euphoria_active() { wanted } else { self.fader };
        let free = self.chart.free_at(t).is_some() || self.chart.fader_rests(t);
        let side = wanted != FaderPos::Center && fader == wanted && !self.mix_lost && !free;
        let rate = side as u32 * self.rules.side_points_per_beat
            + self.effect_turned() as u32 * self.rules.dial_points_per_beat;
        if rate == 0 || t > self.chart.end {
            return;
        }
        let tempo = &self.chart.tempo;
        self.carry += (tempo.beat(t) - tempo.beat(self.time)) * rate as f64;
        let whole = self.carry.floor();
        self.carry -= whole;
        self.award(whole as u32);
    }

    /// Scores the first press of a scratch.
    fn start_scratch(&mut self, i: usize, t: f64) {
        if std::mem::replace(&mut self.notes[i].pressed, true) {
            return;
        }
        let (lane, error) = (self.chart.notes[i].lane, t - self.chart.notes[i].start);
        self.sound(lane);
        let points = self.award(self.tap_points(error));
        self.events.push(Event::NoteHit { index: i, lane, error, points });
        self.extend_streak();
    }

    fn tap_points(&self, error: f64) -> u32 {
        self.rules.tap_points + if error.abs() <= self.rules.perfect_window { self.rules.perfect_points } else { 0 }
    }

    fn lose_mix(&mut self, t: f64) {
        if std::mem::replace(&mut self.mix_lost, true) {
            return;
        }
        self.events.push(Event::MixLost);
        self.break_streak();
        let phrase = self.chart.euphoria.iter().position(|p| p.0 <= t && t <= p.1);
        self.phrase_item(phrase, false);
    }

    /// Whether a press would be for something in this chart, for songs that overlap.
    pub fn expects(&self, lane: Lane, t: f64) -> bool {
        let near = self.chart.notes.iter().zip(&self.notes).take_while(|(n, _)| n.start <= t + 0.5);
        near.filter(|(n, _)| n.lane == lane).any(|(n, state)| match n.kind {
            NoteKind::Tap | NoteKind::Hold { .. } => {
                state.phase == Phase::Pending && (t - n.start).abs() <= self.rules.tap_window + EPS
            }
            _ => t >= n.start - 0.5 && t < n.end,
        })
    }

    fn press(&mut self, lane: Lane, t: f64) {
        self.held[lane.index()] = true;
        // Nothing can be hit there, but the press is a mistake all the same.
        let astray = self.astray(lane, t);
        let mut forgiven = false;
        let mut free = None;
        for i in 0..self.notes.len() {
            let n = &self.chart.notes[i];
            if n.start > t + 0.5 {
                break;
            }
            if n.lane != lane {
                continue;
            }
            if n.kind.is_free() {
                // The last tap of many may come late. A note beside it is worth more.
                forgiven |= t >= n.start - 0.5 && t <= n.end + 0.3;
                if t >= n.start - self.rules.tap_window && t < n.end {
                    free = Some(i);
                }
                continue;
            }
            let judged = n.kind.dir().is_some();
            if !judged
                && !astray
                && self.notes[i].phase == Phase::Pending
                && (t - n.start).abs() <= self.rules.tap_window + EPS
            {
                self.hit_tap(i, t);
                return;
            }
            if judged
                && !astray
                && !matches!(self.notes[i].phase, Phase::Hit | Phase::Missed)
                && t >= n.start - self.rules.scratch_slack
                // A tap can start on the exact tick this scratch ends.
                && t < n.end
            {
                self.start_scratch(i, t);
                return;
            }
            // Pressing early for a scratch, or again during a sustain, is not a mistake.
            let lead = if n.kind.scratches() { 0.5 } else { 0.0 };
            forgiven |= !matches!(n.kind, NoteKind::Tap) && t >= n.start - lead && t <= n.end + 0.15;
        }
        if let Some(index) = free {
            if self.is_taken(Freestyle::Sampler, index) {
                return;
            }
            self.sound(lane);
            let points = self.award(self.rules.freestyle_points);
            self.events.push(Event::Freestyle { index, lane, points });
            return;
        }
        // Whoever goes on right after a rewind may press a note that counts already.
        forgiven |= t < self.landed + 2.0 * self.rules.tap_window;
        if !forgiven && self.rules.strict_taps {
            self.events.push(Event::Stray { lane });
            self.break_streak();
        }
    }

    fn hit_tap(&mut self, i: usize, t: f64) {
        let n = &self.chart.notes[i];
        let error = t - n.start;
        let sustained = !matches!(n.kind, NoteKind::Tap);
        // A free scratch joined late would spoil the average.
        if error.abs() <= self.rules.tap_window + EPS {
            self.errors.push(error);
        }
        self.notes[i].perfect = error.abs() <= self.rules.perfect_window;
        self.notes[i].scored_to = n.start.max(t);
        self.resolve_hit(i, self.tap_points(error), error);
        if sustained {
            self.notes[i].phase = Phase::Active;
        }
    }

    fn release(&mut self, lane: Lane, t: f64) {
        self.held[lane.index()] = false;
        for i in 0..self.notes.len() {
            let n = &self.chart.notes[i];
            if n.start > t + self.rules.tap_window {
                break;
            }
            if n.lane == lane && self.notes[i].phase == Phase::Active {
                match n.kind {
                    NoteKind::Scratch { .. } | NoteKind::SlowScratch { .. } => {
                        self.notes[i].phase = Phase::Pending;
                        continue;
                    }
                    // Can be joined again.
                    NoteKind::FreeScratch { .. } | NoteKind::Freestyle { .. } => continue,
                    _ => {}
                }
                let end = n.end;
                self.accrue(i, t.min(end));
                self.notes[i].phase = Phase::Hit;
                self.events.push(Event::HoldEnded { index: i, lane, completed: t >= end - self.rules.tap_window });
            }
        }
    }

    fn motion(&mut self, sign: i32, t: f64) {
        let fresh = sign != self.way || t - self.last_motion > STROKE_GAP;
        (self.stroke, self.way, self.last_motion) = (sign, sign, t);
        if fresh {
            self.spent = [false; 3];
        }
        // Adjacent directional notes can have overlapping timing windows.
        // One report can satisfy only one stroke per lane, and repeated reports
        // from that same motion must not consume a later arrow early.
        let mut closest: [Option<(usize, usize, f64)>; 3] = [None; 3];
        for i in 0..self.notes.len() {
            let n = &self.chart.notes[i];
            if n.start - self.rules.scratch_slack > t {
                break;
            }
            let Some(dir) = n.kind.dir() else { continue };
            let slow = matches!(n.kind, NoteKind::SlowScratch { .. });
            let lane = n.lane;
            let over =
                matches!(self.notes[i].phase, Phase::Hit | Phase::Missed) || t > n.end + self.rules.scratch_slack;
            if over
                || (!slow && self.spent[lane.index()])
                || (!fresh && dir == ScratchDir::Any && t < n.start)
                || !self.held[lane.index()]
                || self.astray(lane, t)
                || (dir == ScratchDir::Up && sign < 0)
                || (dir == ScratchDir::Down && sign > 0)
            {
                continue;
            }
            let done = &self.notes[i].steps;
            let last = done.len() - 1;
            if !slow && dir != ScratchDir::Any {
                let (before, after) = self.rules.arrow_window;
                let step = (0..=last).find(|&k| {
                    let (at, room) = (n.steps[k], n.steps[k + 1] - n.steps[k]);
                    !done[k] && t >= at - before.min(room * 0.25) - EPS && t <= at + after.min(room * 0.6) + EPS
                });
                let Some(step) = step else { continue };
                let gap = (n.steps[step] - t).max(0.0);
                let pick = &mut closest[lane.index()];
                if pick.is_none_or(|(_, _, previous)| gap <= previous) {
                    *pick = Some((i, step, gap));
                }
                continue;
            }
            let now = n.steps[1..=last].partition_point(|&s| s <= t);
            // A stroke may still finish the last step, or already begin the next one.
            let slack = self.rules.scratch_slack.min((n.steps[1] - n.steps[0]) * 0.5);
            let late = (now > 0 && !done[now - 1] && t - n.steps[now] <= slack).then(|| now - 1);
            let early = (fresh && now < last && !done[now + 1] && n.steps[now + 1] - t <= slack).then_some(now + 1);
            let Some(step) = late.or((!done[now]).then_some(now)).or(early) else { continue };
            // Favor the stroke under the needle over the grace period of a
            // neighboring note, including at their shared boundary.
            let gap = (n.start - t).max(t - n.end).max(0.0);
            let pick = &mut closest[lane.index()];
            if pick.is_none_or(|(_, _, previous)| gap <= previous) {
                *pick = Some((i, step, gap));
            }
        }
        for (i, step, _) in closest.into_iter().flatten() {
            let n = &self.chart.notes[i];
            let lane = n.lane;
            let slow = matches!(n.kind, NoteKind::SlowScratch { .. });
            self.notes[i].steps[step] = true;
            self.spent[lane.index()] |= !slow;
            self.sound(lane);
            let points = self.award(if slow { self.rules.slow_step_points } else { self.rules.scratch_step_points });
            let dir = if sign > 0 { ScratchDir::Up } else { ScratchDir::Down };
            self.events.push(Event::ScratchStep { index: i, lane, step, dir, points });
        }
    }

    /// Sustain points up to `to`.
    fn accrue(&mut self, i: usize, to: f64) {
        let n = &self.chart.notes[i];
        let s = &mut self.notes[i];
        if to <= s.scored_to || n.end <= n.start {
            return;
        }
        let beats = (to - s.scored_to) / (n.end - n.start) * n.beats;
        s.scored_to = to;
        let bonus =
            if matches!(n.kind, NoteKind::FreeScratch { .. }) && to - self.last_motion < 0.15 { 2.0 } else { 1.0 };
        s.carry += beats * bonus * self.rules.hold_points_per_beat as f64;
        let whole = s.carry.floor();
        s.carry -= whole;
        self.award(whole as u32);
    }

    fn resolve_hit(&mut self, i: usize, points: u32, error: f64) {
        let (lane, phrase) = (self.chart.notes[i].lane, self.chart.notes[i].phrase);
        self.notes[i].phase = Phase::Hit;
        self.sound(lane);
        let points = self.award(points);
        self.events.push(Event::NoteHit { index: i, lane, error, points });
        self.extend_streak();
        self.phrase_item(phrase, true);
    }

    fn resolve_miss(&mut self, i: usize) {
        let (lane, phrase) = (self.chart.notes[i].lane, self.chart.notes[i].phrase);
        self.notes[i].phase = Phase::Missed;
        self.lane_cut[lane.index()] = Some(self.chart.notes[i].start.max(self.time));
        self.events.push(Event::NoteMissed { index: i, lane });
        self.break_streak();
        self.phrase_item(phrase, false);
    }

    fn award(&mut self, base: u32) -> u32 {
        self.add(base * self.multiplier())
    }

    /// Returns how much it was after the bonus of a deck.
    fn add(&mut self, points: u32) -> u32 {
        let hundredths = points * self.rules.percent + self.rest;
        self.rest = hundredths % 100;
        let points = hundredths / 100;
        self.score = self.score.saturating_add(points);
        let stars = self.star_progress().floor() as u32;
        while self.stars < stars {
            self.stars += 1;
            self.events.push(Event::Star { count: self.stars });
        }
        points
    }

    fn extend_streak(&mut self) {
        if self.mix_lost {
            return;
        }
        let before = self.streak_multiplier();
        self.streak += 1;
        self.best_streak = self.best_streak.max(self.streak);
        let after = self.streak_multiplier();
        if after > before {
            self.events.push(Event::MultiplierUp { multiplier: after });
        }
        if self.clean && self.streak == self.rules.hot_start.0 {
            self.clean = false;
            let points = self.add(self.rules.hot_start.1);
            self.events.push(Event::HotStart { points });
        }
        if self.rules.rewind_streak > 0 && self.streak.is_multiple_of(self.rules.rewind_streak) && self.rewinds == 0 {
            self.rewinds = 1;
            self.events.push(Event::RewindReady);
        }
    }

    fn break_streak(&mut self) {
        self.clean = false;
        if self.streak > 0 {
            self.events.push(Event::StreakLost { streak: self.streak });
            self.streak = 0;
        }
    }

    fn phrase_item(&mut self, phrase: Option<usize>, ok: bool) {
        let Some(index) = phrase else { return };
        let p = &mut self.phrases[index];
        if p.awarded || p.broken {
            return;
        }
        if !ok {
            p.broken = true;
            self.events.push(Event::PhraseBroken { index });
            return;
        }
        p.done += 1;
        if p.done >= p.total {
            p.awarded = true;
            self.bars = (self.bars + 1).min(self.rules.max_euphoria);
            self.events.push(Event::EuphoriaEarned { bars: self.bars });
        }
    }

    fn rewind(&mut self, t: f64) {
        if self.rewinds == 0 || t < self.double_until {
            return;
        }
        let tempo = &self.chart.tempo;
        let to = tempo.seconds_f(tempo.ticks(t) - self.rules.rewind_beats * crate::PPQ as f64).max(0.0);
        self.rewinds -= 1;
        let taken = std::mem::take(&mut self.taken);
        for (i, (n, s)) in self.chart.notes.iter().zip(&mut self.notes).enumerate() {
            if taken.contains(&(Freestyle::Scratch, i)) {
                continue;
            }
            // Notes that started before the landing point stay as they were.
            if n.start > to + self.rules.tap_window || (n.kind.is_free() && n.end > to) {
                *s = NoteState {
                    phase: Phase::Pending,
                    steps: vec![false; s.steps.len()],
                    perfect: false,
                    pressed: false,
                    scored_to: n.start,
                    carry: 0.0,
                };
            }
        }
        self.taken = taken;
        for (f, s) in self.chart.fader.iter().zip(&mut self.fades) {
            if f.time > to + self.rules.fade_window {
                *s = Phase::Pending;
            }
        }
        for (f, s) in self.chart.spikes.iter().zip(&mut self.spikes) {
            if f.time > to + self.rules.spike_window {
                *s = Phase::Pending;
            }
        }
        for (z, pot) in self.chart.free_fader.iter().zip(&mut self.pots).filter(|(z, _)| z.1 > to) {
            // What was collected before the landing point is lost with the rest of it, and all of it can be had again.
            debug_assert!(z.0 < t || pot.last.is_none());
            *pot = Pot::default();
        }
        // Earned phrases stay earned. Recount the others.
        for (index, p) in self.phrases.iter_mut().enumerate().filter(|(_, p)| !p.awarded) {
            let states =
                self.chart.notes.iter().zip(&self.notes).filter(|(n, _)| n.phrase == Some(index)).map(|(_, s)| s.phase);
            let fades =
                self.chart.fader.iter().zip(&self.fades).filter(|(f, _)| f.phrase == Some(index)).map(|(_, &s)| s);
            let spikes =
                self.chart.spikes.iter().zip(&self.spikes).filter(|(f, _)| f.phrase == Some(index)).map(|(_, &s)| s);
            (p.done, p.broken) = states.chain(fades).chain(spikes).fold((0, false), |(done, broken), s| {
                (done + matches!(s, Phase::Hit | Phase::Active) as u32, broken || s == Phase::Missed)
            });
        }
        if let Some(end) = &mut self.euphoria_end_beat {
            *end -= self.rules.rewind_beats.min(tempo.beat(t));
        }
        self.lane_cut = [None; 3];
        self.double_until = t;
        self.landed = to;
        self.time = to;
        self.last_motion = f64::NEG_INFINITY;
        self.spent = [false; 3];
        self.dial.until = f64::NEG_INFINITY;
        (self.wrong_since, self.mix_lost) = (None, false);
        self.finished = false;
        self.events.push(Event::Rewound { from: t, to });
    }
}

#[cfg(test)]
mod tests;
