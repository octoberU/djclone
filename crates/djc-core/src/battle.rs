//! Two players on one song. Each has a [`Session`]; this decides about everything between them: the rewind they
//! share, freestyle sections only one of them gets, checkpoints, banked streaks, and who wins.
//!
//! The rules are those of DJ Hero 2, as its help texts and settings on the disc describe them.

use crate::bot::{self, Task};
use crate::chart::{Chart, Compiled, Difficulty, FaderPos, Lane, NoteKind};
use crate::engine::{Action, Event, Freestyle, Input, Session, Tally};
use crate::power::Power;
use crate::rules::Rules;
use crate::time::TempoMap;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The mix is divided into parts. Whoever hits more in one wins it, and whoever wins most of them wins the mix.
    #[default]
    Checkpoint,
    /// The same in a mix made for two, where the players take turns. It always goes on to the end.
    DjBattle,
    /// Whoever is higher in stars at the end wins. The only one with a rewind.
    Stars,
    /// The same with a power deck for each.
    PowerDecks,
    /// The longest streak that was banked wins.
    Streak,
    /// All banked streaks together count.
    Accumulator,
}

impl Mode {
    pub const ALL: [Self; 6] =
        [Self::DjBattle, Self::Checkpoint, Self::Stars, Self::PowerDecks, Self::Streak, Self::Accumulator];

    pub fn checkpoints(self) -> bool {
        matches!(self, Self::Checkpoint | Self::DjBattle)
    }

    pub fn stars(self) -> bool {
        matches!(self, Self::Stars | Self::PowerDecks)
    }

    pub fn banks(self) -> bool {
        matches!(self, Self::Streak | Self::Accumulator)
    }
}

/// Something that concerns both players. `who` is 0 or 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clash {
    RewindReady {
        who: usize,
    },
    /// `who` has it now.
    RewindStolen {
        who: usize,
    },
    /// The other player cannot do anything until the song is back where it was.
    RewindUsed {
        who: usize,
    },
    LockoutOver {
        who: usize,
    },
    /// `who` was first in a freestyle section.
    Taken {
        who: usize,
        what: Freestyle,
    },
    Checkpoint {
        index: usize,
        winner: Option<usize>,
    },
    Banked {
        who: usize,
        streak: u32,
        by_itself: bool,
    },
    ExtraBank {
        who: usize,
    },
    OutOfBanks {
        who: usize,
    },
    /// Nobody can catch up any more, so the mix ends early.
    Knockout {
        who: usize,
    },
    Over {
        winner: Option<usize>,
    },
}

/// Banks for each player at the start.
const BANKS: u32 = 3;
/// Seconds after a checkpoint until everything before it is judged.
const SETTLE: f64 = 0.35;

#[derive(Clone, Debug, Default)]
struct Side {
    /// Streak that earns the rewind, or takes it from the other player.
    goal: u32,
    /// Where in the streak the count for it began.
    since: u32,
    /// What the hands did while they were locked out.
    held: [bool; 3],
    fader: FaderPos,
    /// Presses with nothing to hit, by time.
    strays: Vec<f64>,
    /// Points from freestyle sections, by time.
    skill: Vec<(f64, u32)>,
    banks: u32,
    banked: Vec<u32>,
    rewinds: u32,
}

pub struct Battle {
    pub mode: Mode,
    pub sides: [Session; 2],
    state: [Side; 2],
    /// Ends of the checkpoints, and who won those that are over.
    marks: Vec<f64>,
    results: Vec<Option<usize>>,
    /// The player with the rewind. There is only one.
    rewind: Option<usize>,
    /// The player who is locked out, and until when.
    locked: Option<(usize, f64)>,
    winner: Option<Option<usize>>,
    knockout: bool,
    clashes: Vec<Clash>,
    events: Vec<(usize, Event)>,
}

/// The two charts of a battle and the ends of its checkpoints.
pub fn prepare(charts: [&Chart; 2], tempo: &TempoMap) -> Result<([Arc<Compiled>; 2], Vec<f64>), String> {
    // Those of the chart with fewer notes, so that both have something to play in each.
    let marks = charts.map(Chart::checkpoints).into_iter().min_by_key(Vec::len).unwrap_or_default();
    let marks = marks.into_iter().map(|t| tempo.seconds(t)).collect();
    let [a, b] = [0, 1].map(|who| charts[who].side(who).compile(tempo).map(Arc::new));
    Ok(([a?, b?], marks))
}

/// Streak that earns the shared rewind.
pub fn rewind_goal(d: Difficulty) -> u32 {
    [30, 40, 50, 60][d as usize]
}

impl Battle {
    /// Power decks are only used in the mode for them.
    pub fn new(
        mode: Mode,
        charts: [Arc<Compiled>; 2],
        difficulties: [Difficulty; 2],
        powers: [Option<Power>; 2],
        marks: Vec<f64>,
    ) -> Self {
        let mut who = 0..;
        let mut sides = charts.map(|chart| {
            let who = who.next().expect("two players");
            let rules = Rules { rewind_streak: 0, ..Rules::for_difficulty(difficulties[who]) };
            Session::with_power(chart, rules, powers[who].filter(|_| mode == Mode::PowerDecks))
        });
        let state = difficulties.map(|d| Side { goal: rewind_goal(d), banks: BANKS, ..Default::default() });
        if mode.banks() {
            sides.iter_mut().for_each(|s| s.set_bars(BANKS));
        }
        Self {
            mode,
            sides,
            state,
            marks: if mode.checkpoints() { marks } else { vec![] },
            results: vec![],
            rewind: None,
            locked: None,
            winner: None,
            knockout: false,
            clashes: vec![],
            events: vec![],
        }
    }

    pub fn input(&mut self, who: usize, input: Input) {
        if self.winner.is_some() {
            return;
        }
        match input.action {
            Action::Down(lane) => self.state[who].held[lane.index()] = true,
            Action::Up(lane) => self.state[who].held[lane.index()] = false,
            Action::Fader(pos) => self.state[who].fader = pos,
            _ => {}
        }
        if self.is_locked(who) {
            return;
        }
        match input.action {
            Action::Rewind => self.use_rewind(who, input.time),
            Action::Euphoria if self.mode.banks() => self.bank(who, false),
            _ => {
                self.sides[who].input(input);
                self.listen(who);
            }
        }
    }

    /// Judges everything up to `t`.
    pub fn advance(&mut self, t: f64) {
        if self.winner.is_some() {
            return;
        }
        if let Some((who, _)) = self.locked.filter(|l| t >= l.1) {
            self.locked = None;
            self.unlock(who, t);
        }
        for who in 0..2 {
            if !self.is_locked(who) {
                self.sides[who].advance(t);
                self.listen(who);
            }
        }
        self.settle();
    }

    fn unlock(&mut self, who: usize, t: f64) {
        let side = &self.state[who];
        for lane in Lane::ALL.into_iter().filter(|l| !side.held[l.index()]) {
            self.sides[who].input(Input { time: t, action: Action::Up(lane) });
        }
        self.sides[who].input(Input { time: t, action: Action::Fader(side.fader) });
        self.clashes.push(Clash::LockoutOver { who });
    }

    fn use_rewind(&mut self, who: usize, t: f64) {
        if self.rewind != Some(who) || self.locked.is_some() || self.sides[who].replaying() {
            return;
        }
        self.sides[1 - who].advance(t);
        self.listen(1 - who);
        self.sides[who].input(Input { time: t, action: Action::Rewind });
        self.listen(who);
        if self.sides[who].rewinds() > 0 {
            return;
        }
        self.rewind = None;
        self.state[who].rewinds += 1;
        self.locked = Some((1 - who, self.sides[1 - who].time()));
        for k in 0..2 {
            self.state[k].since = self.sides[k].streak();
        }
        let to = self.sides[who].time();
        self.state[who].strays.retain(|&s| s < to);
        self.state[who].skill.retain(|s| s.0 < to);
        self.clashes.push(Clash::RewindUsed { who });
    }

    fn bank(&mut self, who: usize, by_itself: bool) {
        let (side, session) = (&mut self.state[who], &mut self.sides[who]);
        // Only the best one counts, so a shorter one is not worth a bank.
        let least = if self.mode == Mode::Streak { side.banked.iter().max().copied().unwrap_or(0) } else { 0 };
        if session.streak() <= least {
            return;
        }
        if side.banks == 0 && !by_itself {
            self.clashes.push(Clash::OutOfBanks { who });
            return;
        }
        side.banks = side.banks.saturating_sub(1);
        session.set_bars(side.banks);
        let streak = session.bank();
        side.banked.push(streak);
        self.clashes.push(Clash::Banked { who, streak, by_itself });
    }

    /// Takes the events of a player and looks at what they mean for the other one.
    fn listen(&mut self, who: usize) {
        let events: Vec<Event> = self.sides[who].drain_events().collect();
        let time = self.sides[who].time();
        for e in events {
            match e {
                Event::Stray { .. } => self.state[who].strays.push(time),
                Event::Freestyle { index, points, .. } => {
                    self.state[who].skill.push((time, points));
                    self.first(who, Freestyle::Sampler, self.sides[who].chart.notes[index].start);
                }
                Event::FreeFade { index, points, .. } => {
                    self.state[who].skill.push((time, points));
                    self.first(who, Freestyle::Fader, self.sides[who].chart.free_fader[index].0);
                }
                Event::NoteHit { index, .. }
                    if matches!(self.sides[who].chart.notes[index].kind, NoteKind::FreeScratch { .. }) =>
                {
                    self.first(who, Freestyle::Scratch, self.sides[who].chart.notes[index].start);
                }
                Event::EuphoriaEarned { .. } if self.mode.banks() => {
                    self.state[who].banks += 1;
                    self.sides[who].set_bars(self.state[who].banks);
                    self.clashes.push(Clash::ExtraBank { who });
                }
                _ => {}
            }
            self.events.push((who, e));
        }
        self.count_streak(who);
    }

    /// The other player loses the same section, if that is still untouched.
    fn first(&mut self, who: usize, what: Freestyle, start: f64) {
        let other = &mut self.sides[1 - who];
        let near = |t: f64| (t - start).abs() < 0.05;
        let index = match what {
            Freestyle::Fader => other.chart.free_fader.iter().position(|z| near(z.0)),
            _ => other.chart.notes.iter().position(|n| {
                near(n.start)
                    && match what {
                        Freestyle::Sampler => n.kind.is_free(),
                        _ => matches!(n.kind, NoteKind::FreeScratch { .. }),
                    }
            }),
        };
        let mine = &self.sides[who];
        let taken_from_me = match what {
            Freestyle::Fader => mine.chart.free_fader.iter().position(|z| near(z.0)),
            _ => mine.chart.notes.iter().position(|n| near(n.start) && !matches!(n.kind, NoteKind::Tap)),
        };
        if taken_from_me.is_some_and(|i| mine.is_taken(what, i)) {
            return;
        }
        if let Some(index) = index.filter(|&i| !self.sides[1 - who].is_taken(what, i)) {
            self.sides[1 - who].take(what, index);
            self.clashes.push(Clash::Taken { who, what });
        }
    }

    fn count_streak(&mut self, who: usize) {
        let streak = self.sides[who].streak();
        let side = &mut self.state[who];
        if streak < side.since {
            side.since = 0;
        }
        if !self.mode.stars() || self.rewind == Some(who) || self.locked.is_some() || streak - side.since < side.goal {
            return;
        }
        let stolen = self.rewind.is_some();
        self.rewind = Some(who);
        // The other player starts over, and gets it back with a new streak of full length.
        for k in 0..2 {
            self.state[k].since = self.sides[k].streak();
            self.sides[k].set_rewinds((k == who) as u32);
        }
        self.clashes.push(if stolen { Clash::RewindStolen { who } } else { Clash::RewindReady { who } });
    }

    /// Decides the checkpoints that both players have passed, and the battle.
    fn settle(&mut self) {
        let passed = self.sides[0].time().min(self.sides[1].time());
        while self.marks.get(self.results.len()).is_some_and(|&m| passed >= m + SETTLE) {
            let index = self.results.len();
            let winner = self.leader(index);
            self.results.push(winner);
            self.clashes.push(Clash::Checkpoint { index, winner });
            let beaten = |w: &usize| self.mode == Mode::Checkpoint && self.wins(*w) >= self.needed();
            if let Some(who) = winner.filter(beaten) {
                self.knockout = self.results.len() < self.marks.len();
                if self.knockout {
                    self.clashes.push(Clash::Knockout { who });
                }
                self.end(Some(who));
                return;
            }
        }
        if self.sides.iter().all(|s| s.finished()) {
            if self.mode.banks() {
                (0..2).for_each(|who| self.bank(who, true));
            }
            let [a, b] = [0, 1].map(|who| self.standing(who));
            self.end(if a == b { None } else { Some((b > a) as usize) });
        }
    }

    fn end(&mut self, winner: Option<usize>) {
        if self.winner.is_none() {
            self.winner = Some(winner);
            self.clashes.push(Clash::Over { winner });
        }
    }

    /// What decides at the end.
    fn standing(&self, who: usize) -> (u32, u32) {
        let s = &self.sides[who];
        match self.mode {
            Mode::Checkpoint | Mode::DjBattle => (self.wins(who), 0),
            Mode::Stars | Mode::PowerDecks => ((s.star_progress() * 1000.0) as u32, s.score()),
            Mode::Streak | Mode::Accumulator => (self.banked(who), 0),
        }
    }

    /// The span of a checkpoint in seconds.
    fn part(&self, index: usize) -> (f64, f64) {
        let from = index.checked_sub(1).map_or(f64::NEG_INFINITY, |i| self.marks[i]);
        // The last one takes in everything that is left.
        let to = if index + 1 == self.marks.len() { f64::INFINITY } else { self.marks[index] };
        (from - 0.02, to - 0.02)
    }

    pub fn tally(&self, who: usize, index: usize) -> Tally {
        let (from, to) = self.part(index);
        self.sides[who].tally(from, to)
    }

    /// Who is ahead in a checkpoint. The share of what was hit decides, then timing and stray presses, and then
    /// freestyle points.
    pub fn leader(&self, index: usize) -> Option<usize> {
        let (from, to) = self.part(index);
        let [a, b] = [0, 1].map(|who| self.sides[who].tally(from, to));
        let share = if a.judged == 0 || b.judged == 0 {
            std::cmp::Ordering::Equal
        } else {
            (a.hit as u64 * b.judged as u64).cmp(&(b.hit as u64 * a.judged as u64))
        };
        let inside = |t: f64| (from..to).contains(&t);
        // Two charts can have a different number of notes, so perfect hits are compared by their share too.
        let care = |who: usize, t: Tally| {
            let strays = self.state[who].strays.iter().filter(|&&s| inside(s)).count() as i64;
            (t.perfects as i64 - strays) * 1000 / t.total.max(1) as i64
        };
        let skill = |who: usize| self.state[who].skill.iter().filter(|s| inside(s.0)).map(|s| s.1 as u64).sum::<u64>();
        let order = share.then_with(|| care(0, a).cmp(&care(1, b))).then_with(|| skill(0).cmp(&skill(1)));
        match order {
            std::cmp::Ordering::Greater => Some(0),
            std::cmp::Ordering::Less => Some(1),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// The checkpoint being played, if there are any.
    pub fn current(&self) -> Option<usize> {
        let t = self.sides[0].time().min(self.sides[1].time());
        (!self.marks.is_empty()).then(|| self.marks.partition_point(|&m| m <= t).min(self.marks.len() - 1))
    }

    pub fn marks(&self) -> &[f64] {
        &self.marks
    }
    pub fn results(&self) -> &[Option<usize>] {
        &self.results
    }
    pub fn wins(&self, who: usize) -> u32 {
        self.results.iter().filter(|r| **r == Some(who)).count() as u32
    }
    /// Checkpoints that win the battle. Every draw brings the end closer.
    pub fn needed(&self) -> u32 {
        let draws = self.results.iter().filter(|r| r.is_none()).count();
        (self.marks.len() - draws) as u32 / 2 + 1
    }
    /// The best banked streak, or all of them together.
    pub fn banked(&self, who: usize) -> u32 {
        let all = self.state[who].banked.iter();
        if self.mode == Mode::Accumulator { all.sum() } else { all.max().copied().unwrap_or(0) }
    }
    pub fn banks(&self, who: usize) -> u32 {
        self.state[who].banks
    }
    /// Whether a player leads.
    pub fn leads(&self, who: usize) -> bool {
        self.standing(who) > self.standing(1 - who)
    }
    /// How long a lockout still lasts, in seconds of the song.
    pub fn lockout(&self) -> Option<(usize, f64)> {
        self.locked.map(|(who, until)| (who, until - self.sides[1 - who].time()))
    }
    pub fn rewinds_used(&self, who: usize) -> u32 {
        self.state[who].rewinds
    }
    /// The player who has the rewind.
    pub fn rewind(&self) -> Option<usize> {
        self.rewind
    }
    /// How close a player is to getting the rewind, 0 to 1.
    pub fn rewind_progress(&self, who: usize) -> f32 {
        if self.rewind == Some(who) || !self.mode.stars() {
            return (self.rewind == Some(who)) as u8 as f32;
        }
        let side = &self.state[who];
        (self.sides[who].streak().saturating_sub(side.since) as f32 / side.goal.max(1) as f32).min(1.0)
    }
    pub fn is_locked(&self, who: usize) -> bool {
        self.locked.is_some_and(|l| l.0 == who)
    }
    /// `None` until it is over, `Some(None)` for a draw.
    pub fn winner(&self) -> Option<Option<usize>> {
        self.winner
    }
    pub fn knockout(&self) -> bool {
        self.knockout
    }

    /// How high a player stands on the tower, 0 to 1.
    pub fn height(&self, who: usize) -> f32 {
        match self.mode {
            Mode::Checkpoint | Mode::DjBattle => self.wins(who) as f32 / self.needed().max(1) as f32,
            Mode::Stars | Mode::PowerDecks => self.sides[who].star_progress() / 5.0,
            Mode::Streak | Mode::Accumulator => {
                let least = if self.mode == Mode::Streak { 100 } else { 250 };
                self.banked(who) as f32 / self.banked(0).max(self.banked(1)).max(least) as f32
            }
        }
        .min(1.0)
    }

    pub fn drain_clashes(&mut self) -> std::vec::Drain<'_, Clash> {
        self.clashes.drain(..)
    }
    pub fn drain_events(&mut self) -> std::vec::Drain<'_, (usize, Event)> {
        self.events.drain(..)
    }
}

/// A press or stroke of somebody who played the song before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub time: f64,
    pub lane: Lane,
}

/// Repeatable random numbers.
#[derive(Clone, Debug)]
struct Dice(u64);

impl Dice {
    /// From 0 to 1.
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let x = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ x >> 31) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Plays one side of a battle. It misses as often as it should, and mostly several notes in a row, like people do.
pub struct Rival {
    who: usize,
    plan: Vec<Input>,
    next: usize,
    dice: Dice,
    /// When it next thinks about the rewind, euphoria and its streak.
    think: f64,
    /// How long it keeps a rewind, and since when it has it.
    patience: f64,
    since: Option<f64>,
    /// Streak that it banks.
    greed: u32,
}

impl Rival {
    /// `percent` of the notes are hit, unless there is a recording that tells which.
    pub fn new(who: usize, chart: &Compiled, percent: f32, recording: Option<&[Press]>, seed: u64) -> Self {
        let mut dice = Dice(seed);
        let skill = (percent as f64 / 100.0).clamp(0.05, 1.0);
        // Three misses in a row on average.
        const RUN: f64 = 3.0;
        let (stop, start) = (1.0 / RUN, (1.0 - skill) / skill / RUN);
        let mut slipping = false;
        // Better players are also closer to the beat.
        let spread = 0.012 + 0.05 * (1.0 - skill);
        let plan = bot::run(chart, |task| {
            let error = (dice.roll() + dice.roll() + dice.roll() - 1.5) / 1.5 * spread * 1.6;
            // Whoever sees a freestyle section coming still takes a moment to begin.
            let begin = 0.12 + (1.0 - skill) * 0.6 + 0.35 * dice.roll();
            slipping = if slipping { dice.roll() > stop } else { dice.roll() < start };
            match task {
                Task::Note(n) if n.kind.is_free() => Some(begin),
                Task::Note(n) if matches!(n.kind, NoteKind::FreeScratch { .. }) => {
                    (!slipping).then_some(begin.min((n.end - n.start) * 0.4))
                }
                Task::Note(n) => match recording {
                    Some(all) => {
                        let from = all.partition_point(|p| p.time < n.start - 0.12);
                        let near = all[from..].iter().take_while(|p| p.time < n.start + 0.12);
                        let hit = near.filter(|p| p.lane == n.lane).map(|p| p.time - n.start);
                        let hit = hit.min_by(|a, b| a.abs().total_cmp(&b.abs()));
                        // The recordings are a little off, so only small errors are taken as they are.
                        hit.map(|late| late.clamp(-0.04, 0.04))
                    }
                    None => (!slipping).then_some(error),
                },
                Task::Fade(f) if f.free => Some(begin),
                Task::Fade(_) | Task::Spike(_) => (!slipping).then_some(error),
            }
        });
        let greed = 25 + (dice.roll() * 40.0 * skill) as u32;
        Self { who, plan, next: 0, think: 0.0, patience: 4.0 + 10.0 * dice.roll(), since: None, greed, dice }
    }

    /// What it is about to do.
    pub fn ahead(&self) -> impl Iterator<Item = &Input> {
        self.plan[self.next..].iter()
    }

    /// Everything it does up to `now`. Returns whether it used a rewind, after which the song is somewhere else.
    pub fn play(&mut self, battle: &mut Battle, now: f64) -> bool {
        while let Some(&i) = self.plan.get(self.next).filter(|i| i.time <= now) {
            self.next += 1;
            battle.input(self.who, i);
        }
        if now < self.think || battle.is_locked(self.who) {
            return false;
        }
        self.think = now + 0.25;
        self.since = if battle.rewind() == Some(self.who) { self.since.or(Some(now)) } else { None };
        let s = &battle.sides[self.who];
        let soon = s.chart.notes.iter().any(|n| n.kind.scratches() && (now - 0.1..now + 0.4).contains(&n.start));
        let act = |action| Input { time: now, action };
        if battle.mode.banks() {
            let left = s.chart.end - now;
            if battle.banks(self.who) > 0 && (s.streak() >= self.greed || (left < 4.0 && s.streak() > 8)) {
                self.greed = 25 + (self.dice.roll() * 50.0) as u32;
                battle.input(self.who, act(Action::Euphoria));
            }
        } else if s.bars() > 0 && !s.euphoria_active() && self.dice.roll() < 0.04 * s.bars() as f64 {
            battle.input(self.who, act(Action::Euphoria));
        }
        // Better used than stolen.
        let rushed = battle.rewind_progress(1 - self.who) > 0.75;
        if self.since.is_some_and(|t| now - t > self.patience || (rushed && now - t > 1.0)) && !soon && now > 6.0 {
            battle.input(self.who, act(Action::Rewind));
            if battle.rewind() != Some(self.who) {
                let to = battle.sides[self.who].time();
                self.next = self.plan.partition_point(|i| i.time < to);
                (self.think, self.since) = (to + 1.0, None);
                self.patience = 4.0 + 10.0 * self.dice.roll();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests;
