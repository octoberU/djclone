//! Records what a player does and plays it back with exactly the same result.
//!
//! Only what matters to the judge is kept, in whole milliseconds. A turning platter is one step when it starts and one
//! when it changes; the motion in between is made up here, the same way for the player as for the replay. Inputs can
//! arrive after the judge has passed their time, so a step also says how far the judge was.

use crate::chart::{FaderPos, Lane};
use crate::engine::{Action, Input, SLICE_MS, Session, grid_after};

/// Positions of the effects dial per unit. A full turn is 2 units.
const DIAL_STEPS: f32 = 512.0;
/// Smaller movements of the dial are left out, as are those within so many milliseconds of the last one.
const DIAL_LEAST: i32 = 2;
const DIAL_REST: i32 = 10;
/// More steps than anybody can play in the longest song.
const MOST_STEPS: usize = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Down(Lane),
    Up(Lane),
    /// The platter turns this way from now on, or stops.
    Turn(i8),
    /// The platter is let go without ending the stroke.
    Rest,
    Fader(FaderPos),
    Euphoria,
    Rewind,
    Dial(i16),
}

/// Their position is their code in the file. The dial comes after them.
const CODES: [Act; 15] = [
    Act::Down(Lane::Green),
    Act::Down(Lane::Red),
    Act::Down(Lane::Blue),
    Act::Up(Lane::Green),
    Act::Up(Lane::Red),
    Act::Up(Lane::Blue),
    Act::Turn(0),
    Act::Turn(1),
    Act::Turn(-1),
    Act::Rest,
    Act::Fader(FaderPos::Left),
    Act::Fader(FaderPos::Center),
    Act::Fader(FaderPos::Right),
    Act::Euphoria,
    Act::Rewind,
];
const DIAL: u8 = CODES.len() as u8;
/// Flags next to the code.
const BACK: u8 = 0x10;
const LATE: u8 = 0x20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    /// Milliseconds of song time.
    ms: i32,
    /// The judge was here already, after `ms`.
    judged: Option<i32>,
    act: Act,
}

fn seconds(ms: i32) -> f64 {
    ms as f64 / 1000.0
}

fn millis(seconds: f64) -> i32 {
    (seconds * 1000.0).round() as i32
}

/// The last moment at or before a time at which every run is judged.
fn slice_before(seconds: f64) -> i32 {
    ((seconds * 1000.0 / SLICE_MS as f64 + 1e-6).floor() as i32).saturating_mul(SLICE_MS)
}

/// Drives a session, for the player and the replay alike.
#[derive(Clone, Debug, Default)]
struct Driver {
    turning: i8,
}

impl Driver {
    fn advance(&self, s: &mut Session, to: f64) {
        if self.turning != 0 && s.time().is_finite() {
            loop {
                let time = grid_after(s.time());
                if time > to {
                    break;
                }
                s.input(Input { time, action: Action::Motion(self.turning as i32) });
            }
        }
        s.advance(to);
    }

    fn apply(&mut self, s: &mut Session, step: &Step) {
        if let Some(ms) = step.judged {
            self.advance(s, seconds(ms));
        }
        let time = seconds(step.ms);
        self.advance(s, time);
        let action = match step.act {
            Act::Down(lane) => Action::Down(lane),
            Act::Up(lane) => Action::Up(lane),
            Act::Turn(way) => {
                self.turning = way;
                Action::Motion(way as i32)
            }
            Act::Rest => {
                self.turning = 0;
                return;
            }
            Act::Fader(pos) => Action::Fader(pos),
            Act::Euphoria => Action::Euphoria,
            Act::Rewind => {
                // The record is out of the player's hand until it has landed.
                self.turning = 0;
                Action::Rewind
            }
            Act::Dial(position) => Action::Dial(position as f32 / DIAL_STEPS),
        };
        s.input(Input { time, action });
    }
}

/// Stands between the player and the session, and writes down what goes through.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    steps: Vec<Step>,
    driver: Driver,
    /// How far the session was advanced without an input.
    judged: Option<i32>,
    /// Last position of the dial, and when.
    dial: Option<(i16, i32)>,
    /// The platter has turned since it was last at rest.
    stroking: bool,
}

impl Recorder {
    pub fn input(&mut self, s: &mut Session, input: Input) {
        if !input.time.is_finite() {
            return;
        }
        let ms = millis(input.time);
        let act = match input.action {
            Action::Down(lane) => Act::Down(lane),
            Action::Up(lane) => Act::Up(lane),
            Action::Motion(m) => {
                let way = m.signum() as i8;
                // Goes on by itself.
                if way != 0 && way == self.driver.turning {
                    return;
                }
                // At rest already.
                if way == 0 && !self.stroking {
                    return;
                }
                self.stroking = way != 0;
                Act::Turn(way)
            }
            Action::Fader(pos) => {
                // The first one also starts the clock.
                if pos == s.fader() && !self.steps.is_empty() {
                    return;
                }
                Act::Fader(pos)
            }
            Action::Euphoria => Act::Euphoria,
            Action::Rewind => Act::Rewind,
            Action::Dial(position) => {
                let at = (position.clamp(-1.0, 1.0) * DIAL_STEPS).round() as i16;
                if let Some((last, when)) = self.dial
                    && ((at - last).abs() < DIAL_LEAST as i16 || (0..DIAL_REST).contains(&(ms - when)))
                {
                    return;
                }
                self.dial = Some((at, ms));
                Act::Dial(at)
            }
        };
        self.add(s, ms, act);
    }

    /// The hand is off the platter, or its readings no longer count.
    pub fn rest(&mut self, s: &mut Session, time: f64) {
        if self.driver.turning != 0 && time.is_finite() {
            self.add(s, millis(time), Act::Rest);
        }
    }

    pub fn advance(&mut self, s: &mut Session, to: f64) {
        if !to.is_finite() {
            return;
        }
        let ms = slice_before(to);
        if seconds(ms) > s.time() {
            self.driver.advance(s, seconds(ms));
            self.judged = Some(ms);
        }
    }

    fn add(&mut self, s: &mut Session, ms: i32, act: Act) {
        let step = Step { ms, judged: self.judged.filter(|&j| j > ms), act };
        let before = s.rewinds();
        self.driver.apply(s, &step);
        if act == Act::Rewind && s.rewinds() < before {
            self.judged = None;
        }
        self.steps.push(step);
    }

    pub fn finish(self) -> Replay {
        Replay { steps: self.steps }
    }
}

/// A recorded run. `to_bytes` is meant to be compressed: it keeps similar numbers together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replay {
    steps: Vec<Step>,
}

impl Replay {
    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Plays the whole run at once.
    pub fn run(&self, s: &mut Session) {
        let mut driver = Driver::default();
        self.steps.iter().for_each(|step| driver.apply(s, step));
        let end = s.chart.end + 1.0;
        driver.advance(s, end);
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let (mut codes, mut times, mut rest) = (vec![], vec![], vec![]);
        let (mut time, mut dial) = (0, 0);
        for step in &self.steps {
            let mut code = CODES.iter().position(|&a| a == step.act).map_or(DIAL, |i| i as u8);
            let by = step.ms - std::mem::replace(&mut time, step.ms);
            if by < 0 {
                code |= BACK;
            }
            write(&mut times, by.unsigned_abs());
            if let Some(judged) = step.judged {
                code |= LATE;
                write(&mut rest, (judged - step.ms).unsigned_abs());
            }
            if let Act::Dial(at) = step.act {
                let by = at as i32 - std::mem::replace(&mut dial, at as i32);
                write(&mut rest, ((by << 1) ^ (by >> 31)) as u32);
            }
            codes.push(code);
        }
        let mut out = vec![];
        write(&mut out, self.steps.len() as u32);
        [codes, times, rest].iter().for_each(|part| out.extend(part));
        out
    }

    /// `None` if the data is damaged.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut bytes = bytes;
        let count = read(&mut bytes)? as usize;
        if count > MOST_STEPS {
            return None;
        }
        let (codes, mut times) = bytes.split_at_checked(count)?;
        let mut rest = times;
        for _ in 0..count {
            read(&mut rest)?;
        }
        let (mut time, mut dial) = (0i32, 0i32);
        let mut steps = Vec::with_capacity(count);
        for &code in codes {
            let by = i32::try_from(read(&mut times)?).ok()?;
            time = time.checked_add(if code & BACK != 0 { -by } else { by })?;
            // Two hours is the longest song, and its audio may be shifted by as much.
            if time.unsigned_abs() > 5 * 3_600_000 {
                return None;
            }
            let judged = if code & LATE != 0 {
                let late = i32::try_from(read(&mut rest)?).ok().filter(|&l| l < 60_000)?;
                Some(time + late)
            } else {
                None
            };
            let act = match code & !(BACK | LATE) {
                DIAL => {
                    let by = read(&mut rest)?;
                    dial = dial.checked_add((by >> 1) as i32 ^ -((by & 1) as i32))?;
                    Act::Dial(i16::try_from(dial).ok().filter(|d| d.abs() <= DIAL_STEPS as i16)?)
                }
                code => *CODES.get(code as usize)?,
            };
            steps.push(Step { ms: time, judged, act });
        }
        rest.is_empty().then_some(Self { steps })
    }
}

/// Plays a [`Replay`] in step with the music.
#[derive(Clone, Debug)]
pub struct Playback {
    replay: Replay,
    next: usize,
    driver: Driver,
}

impl Playback {
    pub fn new(replay: Replay) -> Self {
        Self { replay, next: 0, driver: Driver::default() }
    }

    pub fn restart(&mut self) {
        (self.next, self.driver) = (0, Driver::default());
    }

    /// Everything up to a time. Stops at a rewind, and returns whether there was one.
    pub fn advance(&mut self, s: &mut Session, to: f64) -> bool {
        while let Some(step) = self.replay.steps.get(self.next) {
            if seconds(step.judged.map_or(step.ms, |j| j.max(step.ms))) > to {
                break;
            }
            let before = s.rewinds();
            self.driver.apply(s, step);
            self.next += 1;
            if step.act == Act::Rewind && s.rewinds() < before {
                return true;
            }
        }
        let to = seconds(slice_before(to));
        if to > s.time() {
            self.driver.advance(s, to);
        }
        false
    }
}

/// Seven bits at a time, lowest first.
fn write(out: &mut Vec<u8>, mut n: u32) {
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn read(bytes: &mut &[u8]) -> Option<u32> {
    let mut n = 0u32;
    for shift in (0..35).step_by(7) {
        let (&b, rest) = bytes.split_first()?;
        *bytes = rest;
        n |= ((b & 0x7f) as u32).checked_shl(shift)?;
        if b & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

#[cfg(test)]
mod tests;
