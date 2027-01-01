//! Keys and mouse: a mixer whose controls are wired to a keyboard. To move a control, its cable is pulled out and
//! put into another key.

mod board;
mod draw;
mod rope;

use super::play::{LET_GO, SCRATCH_SPEED};
use crate::app::{Cx, Go, Nav, REPEAT, Screen};
use crate::look;
use crate::theme;
use crate::tune::Tune;
use djc_audio::EffectSetup;
use djc_input::{
    Button, Control, Event, FaderKeys, Forward, Hand, Hands, InputConfig, Kind, Lean, Mouse, Source, code,
};
use djc_platform::host_time;
use djc_ui::anim::{Ease, Spring, Timeline};
use djc_ui::{Canvas, Color, Rect, Vec2, rgb, vec2};
use rope::Rope;
use std::f32::consts::TAU;

/// The mixer, and where the cable of each control leaves it.
const MIXER: Rect = Rect { x: 96.0, y: 178.0, w: 1728.0, h: 304.0 };
const COUNT: usize = Control::ALL.len();
const JACKS: [f32; COUNT] = [163.0, 272.0, 364.0, 456.0, 584.0, 690.0, 796.0, 932.0, 1074.0, 1224.0, 1382.0];
const JACK: f32 = MIXER.y + MIXER.h + 14.0;
const RECORD: (Vec2, f32) = (vec2(1666.0, 330.0), 121.0);
/// The mat, and the size of the mouse that lies on it.
const PAD: Rect = Rect { x: 1274.0, y: 648.0, w: 208.0, h: 330.0 };
const MOUSE: Vec2 = vec2(112.0, 176.0);
const CHOICES: Rect = Rect { x: 1496.0, y: 722.0, w: 328.0, h: 256.0 };
const ROW: f32 = 58.0;
/// How far from the middle of the mat the mouse gets.
const ROOM: Vec2 = vec2(42.0, 68.0);
/// Seconds a plug is in the air.
const FLIGHT: f32 = 0.20;
/// The second cable of a swap follows the first.
const BEHIND: f32 = 0.16;
/// Turns of a record in radians per second, at the platter's reading for that.
const SPIN: f32 = 3.49;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Speed,
    Forward,
    Fader,
    Reset,
}

impl Choice {
    const ALL: [Self; 4] = [Self::Speed, Self::Forward, Self::Fader, Self::Reset];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Control(usize),
    Choice(usize),
}

enum Plug {
    In,
    Loose,
    /// The pointer has it.
    Pulled,
    /// From a place to its key. Starts below 0 if it has to wait.
    Flying(Vec2, f32),
}

struct Cable {
    rope: Rope,
    plug: Plug,
    /// Whether its control is there, and how much of that shows.
    used: bool,
    shown: f32,
    /// How clearly it can be seen, up to 1.
    clear: f32,
    /// Its control is being used, and how much that still shows.
    down: bool,
    lit: f32,
    /// Seconds since it was last pressed.
    since: f32,
}

/// A control that waits for its new key.
#[derive(Clone, Copy)]
struct Ask {
    who: usize,
    since: f32,
}

struct Wave {
    at: Vec2,
    t: f32,
    color: Color,
}

pub struct Patch {
    t: Timeline,
    cables: Vec<Cable>,
    cord: Rope,
    focus: Focus,
    /// The control to come back to from the choices.
    was: usize,
    since: f32,
    ask: Option<Ask>,
    /// Keys that are down. The one that was just chosen does nothing else until it is up.
    held: Vec<u8>,
    spent: Option<u8>,
    repeat: Option<(Nav, f32)>,
    /// The picture of the keyboard.
    keys: Vec<(u8, Rect)>,
    /// How far each key is down.
    depth: Vec<Spring>,
    waves: Vec<Wave>,
    drops: Vec<Wave>,
    /// What the pointer is on, from the last frame.
    pointer: Vec2,
    fader: Spring,
    knob: Spring,
    /// Of the record: its angle, the reading of the platter, and seconds since that moved.
    angle: f32,
    raw: i32,
    hand: Hand,
    still: f32,
    speed: f32,
    back: f32,
    mouse: Vec2,
    /// Which way the hand rubs, and the angle of the direction that is forward then.
    lean: Lean,
    sideways: bool,
    forward: Spring,
    /// What the menu music was told: speed of the record and position of the dial.
    heard: (Option<f32>, f32),
    in_song: bool,
    leave: bool,
}

/// In colors that tell the cables apart.
fn color(control: Control) -> Color {
    match control {
        Control::Green => theme::GREEN,
        Control::Red => theme::RED,
        Control::Blue => theme::BLUE,
        Control::FaderLeft | Control::FaderMiddle | Control::FaderRight => look::ACID,
        Control::EffectsLeft | Control::EffectsRight => rgb(0xf07a12),
        Control::Euphoria => rgb(0x5a6cff),
        Control::Rewind => look::PAPER,
        Control::Pause => look::DUST,
    }
}

/// The place of a control on the mixer.
fn place(control: Control) -> usize {
    Control::ALL.iter().position(|c| *c == control).unwrap_or(0)
}

/// Controls that belong together on the mixer.
fn section(who: usize) -> u8 {
    match Control::ALL[who] {
        Control::Green | Control::Red | Control::Blue => 0,
        Control::FaderLeft | Control::FaderMiddle | Control::FaderRight => 1,
        Control::EffectsLeft | Control::EffectsRight => 2,
        Control::Euphoria => 3,
        Control::Rewind => 4,
        Control::Pause => 5,
    }
}

impl Patch {
    /// `in_song`: a song waits behind it, whose sound must stay as it is.
    pub fn new(cx: &Cx, in_song: bool) -> Self {
        let cable = |(x, control): (f32, Control)| Cable {
            rope: Rope::new(vec2(x, JACK - 600.0), 130.0),
            plug: Plug::Loose,
            used: control.used(cx.settings.input.fader_keys),
            shown: if control.used(cx.settings.input.fader_keys) { 1.0 } else { 0.0 },
            clear: 1.0,
            down: false,
            lit: 0.0,
            since: 9.0,
        };
        Self {
            t: Timeline::default(),
            cables: JACKS.into_iter().zip(Control::ALL).map(cable).collect(),
            cord: Rope::new(vec2(RECORD.0.x, JACK - 600.0), 200.0),
            focus: Focus::Control(place(Control::Green)),
            was: place(Control::Green),
            since: 9.0,
            ask: None,
            held: vec![],
            spent: None,
            repeat: None,
            keys: board::keys(&cx.settings.input),
            depth: vec![Spring::new(0.0, 11.0, 0.55); 256],
            waves: vec![],
            drops: vec![],
            pointer: vec2(-1000.0, 0.0),
            fader: Spring::new(0.0, 9.0, 0.75),
            knob: Spring::new(0.0, 7.0, 0.8),
            angle: 0.0,
            raw: 0,
            hand: Hand::default(),
            still: 9.0,
            speed: 0.0,
            back: 0.0,
            mouse: Vec2::ZERO,
            lean: Lean::default(),
            sideways: false,
            forward: Spring::new(turn(cx.settings.input.mouse.forward, false), 5.0, 0.6),
            heard: (None, 0.0),
            in_song,
            leave: false,
        }
    }

    /// With the middle of the crossfader chosen, which needs [`FaderKeys::Three`].
    pub fn at_crossfader(cx: &Cx) -> Self {
        let was = place(Control::FaderMiddle);
        Self { was, focus: Focus::Control(was), ..Self::new(cx, false) }
    }

    /// Open for a while, with some buttons pressed and keys held. For pictures.
    pub fn show(&mut self, cx: &mut Cx, buttons: &[Button], keys: &[u8]) {
        let wait = |s: &mut Self, cx: &mut Cx, n| (0..n).for_each(|_| _ = s.update(cx, 1.0 / 120.0));
        let send =
            |s: &mut Self, cx: &mut Cx, kind| _ = s.input(cx, &Event { time: 0.0, source: Source::Keyboard, kind });
        wait(self, cx, 240);
        if !buttons.contains(&Button::Confirm) {
            keys.iter().for_each(|&code| send(self, cx, Kind::Key { code, down: true }));
        }
        for &button in buttons {
            for down in [true, false] {
                send(self, cx, Kind::Button { button, down });
            }
            wait(self, cx, 10);
        }
    }

    /// Where the mixer is, and the rest below it, while they come in.
    fn away(&self) -> (f32, f32) {
        let left = |delay| 1.0 - self.t.ease(delay, 0.5, Ease::OutQuint);
        (-600.0 * left(0.25), 700.0 * left(0.32))
    }

    fn jack(&self, who: usize) -> Vec2 {
        vec2(JACKS[who], JACK + self.away().0)
    }

    fn mouse_at(&self) -> Vec2 {
        PAD.center() + self.mouse + vec2(0.0, self.away().1)
    }

    /// Areas of the mouse, from its middle.
    fn part(code: u8) -> Option<Rect> {
        let (w, h) = (MOUSE.x / 2.0, MOUSE.y / 2.0);
        Some(match code {
            code::LEFT_BUTTON => Rect::new(-w, -h, w - 13.0, 74.0),
            code::RIGHT_BUTTON => Rect::new(13.0, -h, w - 13.0, 74.0),
            code::WHEEL_UP => Rect::new(-13.0, -h, 26.0, 26.0),
            code::MIDDLE_BUTTON => Rect::new(-13.0, 26.0 - h, 26.0, 26.0),
            code::WHEEL_DOWN => Rect::new(-13.0, 52.0 - h, 26.0, 26.0),
            code::SIDE_FORWARD => Rect::new(-w - 8.0, -10.0, 22.0, 32.0),
            code::SIDE_BACK => Rect::new(-w - 8.0, 26.0, 22.0, 32.0),
            _ => return None,
        })
    }

    /// Where a plug goes into a key.
    fn socket(&self, code: u8) -> Option<Vec2> {
        if let Some(r) = Self::part(code) {
            return Some(self.mouse_at() + r.center());
        }
        let &(_, r) = self.keys.iter().find(|k| k.0 == code)?;
        let x = if r.w > 3.0 * board::UNIT { r.center().x } else { r.right() - 17.0 };
        Some(vec2(x, r.y + 24.0 + 7.0 * self.depth[code as usize].value + self.away().1))
    }

    /// The key in the picture that is at a place.
    fn key_at(&self, at: Vec2) -> Option<u8> {
        let on = at - self.mouse_at();
        let part = code::all().find(|&c| Self::part(c).is_some_and(|r| r.contains(on)));
        part.or_else(|| {
            let found = self.keys.iter().find(|k| k.1.contains(at));
            found.map(|k| k.0).filter(|&c| code::usable(c))
        })
    }

    /// The part of the mixer that belongs to a control.
    fn area(&self, who: usize) -> Rect {
        let half = |other: usize| (JACKS[other] - JACKS[who]).abs() / 2.0;
        let left = (0..who).rev().find(|&i| self.cables[i].used).map_or(60.0, half);
        let right = (who + 1..COUNT).find(|&i| self.cables[i].used).map_or(70.0, half);
        Rect::new(JACKS[who] - left, MIXER.y + 30.0, left + right, MIXER.h + 10.0)
    }

    fn control_at(&self, at: Vec2) -> Option<usize> {
        (0..COUNT).find(|&i| self.cables[i].used && self.area(i).contains(at))
    }

    /// The next control to the right, or to the left.
    fn beside(&self, who: usize, right: bool) -> usize {
        let step = if right { 1 } else { COUNT - 1 };
        (1..COUNT).map(|n| (who + n * step) % COUNT).find(|&i| self.cables[i].used).unwrap_or(who)
    }

    fn row(i: usize) -> Rect {
        Rect::new(CHOICES.x, CHOICES.y + 12.0 + i as f32 * ROW, CHOICES.w, ROW)
    }
}

/// The turn from up to the direction that is forward.
fn turn(forward: Forward, sideways: bool) -> f32 {
    let quarters = match sideways {
        true if forward.right() => 1.0,
        true => -1.0,
        false if forward.up() => 0.0,
        false => 2.0,
    };
    quarters * TAU / 4.0
}

/// The next speed of the mouse, in finer steps where it is slow.
fn faster(speed: f32, d: f32) -> f32 {
    let step = if speed + 0.01 * d < 1.0 { 0.05 } else { 0.1 };
    (((speed / step).round() + d) * step).clamp(Mouse::LEAST, Mouse::MOST)
}

impl Patch {
    fn select(&mut self, cx: &mut Cx, to: Focus) {
        if self.focus != to {
            self.focus = to;
            self.since = 0.0;
            if let Focus::Control(i) = to {
                self.was = i;
            }
            cx.play_sfx(|s| &s.tick);
        }
    }

    /// Pulls out the cable of a control.
    fn begin(&mut self, cx: &mut Cx, who: usize, pulled: bool) {
        self.put_back();
        self.select(cx, Focus::Control(who));
        self.ask = Some(Ask { who, since: 0.0 });
        let cable = &mut self.cables[who];
        cable.plug = if pulled { Plug::Pulled } else { Plug::Loose };
        cable.rope.kick(vec2(420.0 * if who.is_multiple_of(2) { 1.0 } else { -1.0 }, -260.0));
        cx.play_sfx(|s| &s.page);
    }

    /// Nothing was chosen, so the cable goes back to where it was.
    fn put_back(&mut self) {
        if let Some(Ask { who, .. }) = self.ask.take() {
            self.fly(who, 0.0);
        }
    }

    fn cancel(&mut self, cx: &mut Cx) {
        self.put_back();
        cx.play_sfx(|s| &s.back);
    }

    fn fly(&mut self, who: usize, wait: f32) {
        self.cables[who].plug = Plug::Flying(self.cables[who].rope.end(), -wait);
    }

    fn put(&mut self, cx: &mut Cx, who: usize, code: u8) {
        self.ask = None;
        let other = cx.settings.input.bindings.put(Control::ALL[who], code);
        self.keys = board::keys(&cx.settings.input);
        self.fly(who, 0.0);
        if let Some(i) = Control::ALL.iter().position(|c| Some(*c) == other) {
            self.fly(i, BEHIND);
        }
        cx.input.configure(cx.settings.input.clone());
    }

    /// A key went down.
    fn struck(&mut self, cx: &mut Cx, code: u8) {
        let bound = cx.settings.input.control(code);
        if let Some(at) = self.socket(code) {
            self.waves.push(Wave { at, t: 0.0, color: bound.map_or(look::PAPER, color) });
        }
        if let Some(ask) = self.ask {
            let left = code == code::LEFT_BUTTON;
            // The click that pulled the cable out may only arrive now.
            if left && (ask.since < 0.12 || matches!(self.cables[ask.who].plug, Plug::Pulled)) {
                return;
            }
            self.spent = Some(code);
            if code == code::ESCAPE && Control::ALL[ask.who] != Control::Pause {
                return self.cancel(cx);
            }
            // A click is on something in the picture, or stands for itself.
            if let (true, Some(who)) = (left, self.control_at(self.pointer)) {
                return if who == ask.who { self.cancel(cx) } else { self.begin(cx, who, false) };
            }
            let meant = self.key_at(self.pointer).filter(|_| left).unwrap_or(code);
            return self.put(cx, ask.who, meant);
        }
        let Some(who) = Control::ALL.iter().position(|c| Some(*c) == bound) else { return };
        self.cables[who].since = 0.0;
        match Control::ALL[who] {
            Control::Euphoria => {
                let at = self.art(who);
                self.drops.push(Wave { at, t: 0.0, color: Color::WHITE });
                cx.play_sfx(|s| &s.euphoria);
            }
            Control::Rewind => {
                self.back = 1.0;
                cx.play_sfx(|s| &s.rewind);
            }
            _ => {}
        }
    }

    fn adjust(&mut self, cx: &mut Cx, choice: Choice, d: f32) {
        let input = &mut cx.settings.input;
        match choice {
            Choice::Speed => {
                let was = input.mouse.sensitivity;
                input.mouse.sensitivity = faster(was, d);
                if input.mouse.sensitivity == was {
                    return;
                }
            }
            Choice::Forward => {
                let n = Forward::ALL.len() as i32;
                let i = Forward::ALL.iter().position(|f| *f == input.mouse.forward).unwrap_or(0) as i32;
                input.mouse.forward = Forward::ALL[(i + d as i32).rem_euclid(n) as usize];
            }
            Choice::Fader => {
                let n = FaderKeys::ALL.len() as i32;
                let i = FaderKeys::ALL.iter().position(|f| *f == input.fader_keys).unwrap_or(0) as i32;
                let old = input.clone();
                input.set_fader_keys(FaderKeys::ALL[(i + d as i32).rem_euclid(n) as usize]);
                self.rewire(cx, &old);
            }
            Choice::Reset => return,
        }
        cx.input.configure(cx.settings.input.clone());
        cx.play_sfx(|s| &s.tick);
    }

    /// The cables go where the keys are now, and controls come or go.
    fn rewire(&mut self, cx: &Cx, old: &InputConfig) {
        let input = &cx.settings.input;
        self.keys = board::keys(input);
        for (cable, control) in self.cables.iter_mut().zip(Control::ALL) {
            cable.used = control.used(input.fader_keys);
        }
        if !self.cables[self.was].used {
            self.was = self.beside(self.was, false);
        }
        let moved = (0..COUNT).filter(|&i| self.cables[i].used);
        let moved: Vec<usize> = moved.filter(|&i| old.code(Control::ALL[i]) != input.code(Control::ALL[i])).collect();
        for (n, who) in moved.into_iter().enumerate() {
            self.fly(who, 0.05 * n as f32);
        }
    }

    /// Everything on this screen goes back to how it came.
    fn reset(&mut self, cx: &mut Cx) {
        let new = InputConfig::default();
        let input = &mut cx.settings.input;
        let old = input.clone();
        (input.bindings, input.mouse, input.fader_keys) = (new.bindings, new.mouse, new.fader_keys);
        self.rewire(cx, &old);
        cx.input.configure(cx.settings.input.clone());
        cx.play_sfx(|s| &s.confirm);
    }

    fn steer(&mut self, cx: &mut Cx, nav: Nav) {
        if self.ask.is_some() {
            if nav == Nav::Back {
                self.cancel(cx);
            }
            return;
        }
        match (self.focus, nav) {
            (_, Nav::Back) => self.leave = true,
            (Focus::Control(i), Nav::Left) => self.select(cx, Focus::Control(self.beside(i, false))),
            (Focus::Control(i), Nav::Right) => self.select(cx, Focus::Control(self.beside(i, true))),
            (Focus::Control(_), Nav::Down) => self.select(cx, Focus::Choice(0)),
            (Focus::Control(i), Nav::Confirm) => self.begin(cx, i, false),
            (Focus::Choice(0), Nav::Up) => self.select(cx, Focus::Control(self.was)),
            (Focus::Choice(i), Nav::Up) => self.select(cx, Focus::Choice(i - 1)),
            (Focus::Choice(i), Nav::Down) if i + 1 < Choice::ALL.len() => self.select(cx, Focus::Choice(i + 1)),
            (Focus::Choice(i), Nav::Left) => self.adjust(cx, Choice::ALL[i], -1.0),
            (Focus::Choice(i), Nav::Right) => self.adjust(cx, Choice::ALL[i], 1.0),
            (Focus::Choice(i), Nav::Confirm) => match Choice::ALL[i] {
                Choice::Speed => {}
                Choice::Reset => self.reset(cx),
                choice => self.adjust(cx, choice, 1.0),
            },
            _ => {}
        }
    }

    /// The menu music goes along with the record and the dial.
    fn sound(&mut self, cx: &mut Cx) {
        if self.in_song || !cx.audio.clock().running() {
            return;
        }
        let now = host_time();
        let held = self.hand.rested(now) < LET_GO && self.ask.is_none();
        let speed = held.then(|| self.hand.speed(now) / SCRATCH_SPEED);
        if speed != self.heard.0 {
            cx.audio.scratch(Tune::LANE, speed);
        }
        // The keys rarely stop exactly in the middle.
        let dial = if self.knob.target.abs() < 0.05 { 0.0 } else { self.knob.target };
        if dial != self.heard.1 {
            if self.heard.1 == 0.0 {
                let effect = djc_core::Effect::Filter;
                cx.audio.effect(Some(EffectSetup { effect, stems: [true; 4], grid: 0.0, beat: 0.5 }));
            }
            cx.audio.dial(dial);
            if dial == 0.0 {
                cx.audio.effect(None);
            }
        }
        self.heard = (speed, dial);
    }

    fn silence(&mut self, cx: &mut Cx) {
        if self.heard.0.take().is_some() {
            cx.audio.scratch(Tune::LANE, None);
        }
        if std::mem::take(&mut self.heard.1) != 0.0 {
            cx.audio.effect(None);
        }
    }

    /// Moves the plugs, and returns those that have just gone in.
    fn wires(&mut self, config: &InputConfig, dt: f32) -> Vec<usize> {
        let mut landed = vec![];
        for i in 0..self.cables.len() {
            let from = self.jack(i);
            let home = config.code(Control::ALL[i]).and_then(|c| self.socket(c));
            let pointer = self.pointer;
            let cable = &mut self.cables[i];
            let to = match (&mut cable.plug, home) {
                (Plug::Pulled, _) => Some(pointer),
                (Plug::Loose, _) | (Plug::Flying(..), None) => None,
                (Plug::In, home) => home,
                (Plug::Flying(start, t), Some(home)) => {
                    *t += dt;
                    let (k, start) = ((*t / FLIGHT).clamp(0.0, 1.0), *start);
                    if k == 1.0 {
                        cable.plug = Plug::In;
                        landed.push(i);
                        Some(home)
                    } else if k == 0.0 {
                        Some(start)
                    } else {
                        // Up over the key, then straight down into it.
                        let above = home - vec2(0.0, 150.0);
                        let (a, b) = (start.lerp(above, Ease::OutCubic.at(k)), above.lerp(home, k * k));
                        Some(a.lerp(b, k * k))
                    }
                }
            };
            if home.is_none() && !matches!(cable.plug, Plug::Pulled) {
                cable.plug = Plug::Loose;
            }
            let want = match to {
                Some(to) => from.distance(to - vec2(0.0, draw::GRIP)) * 1.012 + 6.0,
                None if cable.used => 128.0,
                // Back into the mixer.
                None => 20.0,
            };
            let rate = if to.is_some() { 26.0 } else { 14.0 };
            cable.rope.length += (want - cable.rope.length) * (1.0 - (-rate * dt).exp());
            cable.rope.tick(from, to.map(|to| to - vec2(0.0, draw::GRIP)), dt);
        }
        let (from, to) = (vec2(RECORD.0.x, JACK + self.away().0), self.mouse_at() - vec2(0.0, MOUSE.y / 2.0));
        self.cord.length = from.distance(to) * 1.04 + 10.0;
        self.cord.tick(from, Some(to), dt);
        landed
    }
}

impl Screen for Patch {
    fn raw(&self) -> bool {
        true
    }

    fn hands(&self, _: &Cx) -> Hands {
        Hands::Binding
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        match e.kind {
            Kind::Key { code, down: true } => {
                self.held.push(code);
                self.struck(cx, code);
            }
            Kind::Key { code, down: false } => {
                self.held.retain(|c| *c != code);
                self.spent = self.spent.filter(|c| *c != code);
            }
            Kind::Button { button, down } => {
                let own = e.source == Source::Keyboard;
                let nav = match button {
                    Button::Up => Nav::Up,
                    Button::Down => Nav::Down,
                    Button::Left => Nav::Left,
                    Button::Right => Nav::Right,
                    Button::Confirm => Nav::Confirm,
                    Button::Back => Nav::Back,
                    // The keys of these only light up here.
                    Button::Green if !own => Nav::Confirm,
                    Button::Red if !own => Nav::Back,
                    _ => return Go::Stay,
                };
                let arrow = !matches!(nav, Nav::Confirm | Nav::Back);
                if !down {
                    self.repeat = self.repeat.filter(|r| r.0 != nav);
                } else if !own || self.spent.is_none() {
                    self.repeat = arrow.then_some((nav, REPEAT.0));
                    self.steer(cx, nav);
                }
            }
            Kind::Platter { raw, .. } => {
                self.raw = raw;
                self.hand.read(raw, e.time);
                if raw != 0 {
                    self.still = 0.0;
                }
            }
            Kind::Fader { position, .. } => self.fader.target = position,
            Kind::Effects(v) => self.knob.target = v,
            Kind::Mouse { x, y } => {
                self.mouse = (self.mouse + vec2(x, y) * 0.09).clamp(-ROOM, ROOM);
                let speed = cx.settings.input.mouse.sensitivity;
                self.sideways = self.lean.sideways(self.t.t as f64, x * speed, y * speed);
            }
            Kind::Connected(_) => {}
        }
        if std::mem::take(&mut self.leave) {
            self.silence(cx);
            cx.save_settings();
            return super::pop(cx);
        }
        Go::Stay
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.since += dt;
        self.still += dt;
        if let Some(ask) = &mut self.ask {
            ask.since += dt;
        }
        // The cables go in one after another when the screen opens.
        for i in 0..COUNT {
            let due = 0.80 + 0.06 * i as f32;
            if self.cables[i].used && self.t.t >= due && self.t.t - dt < due {
                self.fly(i, 0.0);
            }
        }
        if let Some((nav, left)) = &mut self.repeat {
            *left -= dt;
            if *left <= 0.0 {
                *left = REPEAT.1;
                let nav = *nav;
                self.steer(cx, nav);
            }
        }
        for i in self.wires(&cx.settings.input, dt) {
            let Some(code) = cx.settings.input.code(Control::ALL[i]) else { continue };
            let Some(at) = self.socket(code) else { continue };
            let color = color(Control::ALL[i]);
            self.depth[code as usize].velocity += 16.0;
            self.waves.push(Wave { at, t: 0.0, color });
            let opening = self.t.t < 1.8;
            if !opening {
                self.drops.push(Wave { at, t: 0.0, color });
            }
            let sound = if opening { &cx.sfx.tick } else { &cx.sfx.thud };
            cx.audio.sfx(sound, if opening { 0.5 } else { 1.0 }, 0.0, 0.94 + 0.02 * i as f32);
        }
        for (code, d) in self.depth.iter_mut().enumerate() {
            d.target = if self.held.contains(&(code as u8)) { 1.0 } else { 0.0 };
            if d.target != d.value || d.velocity != 0.0 {
                d.tick(dt);
            }
        }
        for (cable, control) in self.cables.iter_mut().zip(Control::ALL) {
            cable.down = cx.settings.input.code(control).is_some_and(|c| self.held.contains(&c));
            cable.lit = if cable.down { 1.0 } else { (cable.lit - dt * 4.0).max(0.0) };
            cable.since += dt;
            let to = if cable.used { 1.0 } else { 0.0 };
            cable.shown += (to - cable.shown) * (1.0 - (-16.0 * dt).exp());
        }
        // The section that is chosen stands out from the others. At first, and beside the mixer, all are the same.
        let chosen = match (self.ask, self.focus) {
            (Some(ask), _) => Some(section(ask.who)),
            (None, Focus::Control(who)) if self.t.t > 2.0 => Some(section(who)),
            _ => None,
        };
        for (i, cable) in self.cables.iter_mut().enumerate() {
            let near = chosen.is_none_or(|s| s == section(i)) || !matches!(cable.plug, Plug::In) || cable.lit > 0.0;
            let (to, rate) = if near { (1.0, 24.0) } else { (0.0, 9.0) };
            cable.clear += (to - cable.clear) * (1.0 - (-rate * dt).exp());
        }
        for list in [&mut self.waves, &mut self.drops] {
            list.iter_mut().for_each(|w| w.t += dt);
            list.retain(|w| w.t < 0.8);
        }
        self.fader.tick(dt);
        self.knob.tick(dt);
        // While the mouse lies still, the arrows show both ways by turns.
        let idle = self.still > 3.0 && (self.still / 3.0) as u32 % 2 == 1;
        let to = turn(cx.settings.input.mouse.forward, self.sideways ^ idle);
        self.forward.target = to + ((self.forward.value - to) / TAU).round() * TAU;
        self.forward.tick(dt);
        // The hand's speed while it moves, and otherwise that of the motor.
        let hand = self.still < 0.16;
        let speed = if hand { self.raw as f32 / SCRATCH_SPEED } else { 1.0 } - 9.0 * self.back;
        self.back = (self.back - dt * 1.6).max(0.0);
        self.speed += (speed - self.speed) * (1.0 - (-24.0 * dt).exp());
        self.angle = (self.angle + self.speed * SPIN * dt).rem_euclid(TAU);
        if self.still > 0.35 {
            self.mouse *= (-7.0 * dt).exp();
        }
        self.sound(cx);
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.draw_all(cx, c);
    }

    fn suspend(&mut self, _: &mut Cx) {
        self.held.clear();
        (self.spent, self.repeat) = (None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    struct Test(Cx, Patch);

    impl Test {
        fn new() -> Self {
            let cx = Cx::new(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), true).unwrap();
            let patch = Patch::new(&cx, false);
            let mut test = Self(cx, patch);
            test.wait(2.0);
            test
        }
        fn wait(&mut self, seconds: f32) {
            for _ in 0..(seconds * 120.0) as u32 {
                self.1.update(&mut self.0, 1.0 / 120.0);
            }
        }
        fn send(&mut self, kind: Kind) -> bool {
            matches!(self.1.input(&mut self.0, &Event { time: 0.0, source: Source::Keyboard, kind }), Go::Pop)
        }
        /// As the input system reports it. Returns whether the screen closed.
        fn tap(&mut self, code: u8, button: Option<Button>) -> bool {
            let mut closed = false;
            for down in [true, false] {
                closed |= self.send(Kind::Key { code, down });
                if let Some(button) = button {
                    closed |= self.send(Kind::Button { button, down });
                }
                self.wait(0.2);
            }
            closed
        }
        fn code(&self, control: Control) -> Option<u8> {
            self.0.settings.input.bindings.code(control)
        }
    }

    const ENTER: u8 = 0x0d;
    const TEST_ROW: f32 = MIXER.y + 120.0;

    #[test]
    fn a_control_gets_the_next_key_and_the_other_one_moves_over() {
        let mut t = Test::new();
        assert!(t.1.cables.iter().all(|c| matches!(c.plug, Plug::In)));
        // The key of a control does nothing in the menu.
        t.tap(b'A', Some(Button::Green));
        assert!(t.1.ask.is_none());
        t.tap(ENTER, Some(Button::Confirm));
        assert!(t.1.ask.is_some() && matches!(t.1.cables[place(Control::Green)].plug, Plug::Loose));
        t.tap(b'S', Some(Button::Red));
        assert!(t.1.ask.is_none());
        assert_eq!((t.code(Control::Green), t.code(Control::Red)), (Some(b'S'), Some(b'A')));
        // Enter itself can be chosen, and does not start over.
        t.tap(ENTER, Some(Button::Confirm));
        t.tap(ENTER, Some(Button::Confirm));
        assert_eq!((t.code(Control::Green), t.1.ask.is_some()), (Some(ENTER), false));
        t.wait(1.0);
        assert!(t.1.cables.iter().all(|c| matches!(c.plug, Plug::In)));
    }

    #[test]
    fn escape_cancels_except_where_it_belongs() {
        let mut t = Test::new();
        t.tap(ENTER, Some(Button::Confirm));
        assert!(!t.tap(code::ESCAPE, Some(Button::Back)));
        assert_eq!((t.code(Control::Green), t.1.ask.is_some()), (Some(b'A'), false));
        t.1.focus = Focus::Control(place(Control::Pause));
        t.tap(ENTER, Some(Button::Confirm));
        t.tap(b'P', None);
        assert_eq!(t.code(Control::Pause), Some(b'P'));
        t.tap(ENTER, Some(Button::Confirm));
        assert!(!t.tap(code::ESCAPE, Some(Button::Back)));
        assert_eq!(t.code(Control::Pause), Some(code::ESCAPE));
        assert!(t.tap(code::ESCAPE, Some(Button::Back)));
    }

    #[test]
    fn a_click_picks_a_key_in_the_picture_or_the_button_itself() {
        let mut t = Test::new();
        t.tap(ENTER, Some(Button::Confirm));
        t.1.pointer = board::PLACE + vec2(0.4, 3.5) * board::UNIT;
        t.tap(code::LEFT_BUTTON, None);
        assert_eq!(t.code(Control::Green), Some(0x14));
        t.tap(ENTER, Some(Button::Confirm));
        t.1.pointer = vec2(960.0, 1190.0);
        t.tap(code::LEFT_BUTTON, None);
        assert_eq!(t.code(Control::Green), Some(code::LEFT_BUTTON));
        t.1.reset(&mut t.0);
        assert_eq!(t.code(Control::Green), Some(b'A'));
    }

    #[test]
    fn a_section_stands_out_together() {
        let mut t = Test::new();
        let clear = |t: &Test| {
            let near = Control::ALL.into_iter().zip(&t.1.cables).filter(|c| c.1.clear > 0.5);
            near.map(|c| c.0).collect::<Vec<_>>()
        };
        t.wait(1.0);
        assert_eq!(clear(&t), [Control::Green, Control::Red, Control::Blue]);
        t.tap(0x25, Some(Button::Left));
        t.wait(1.0);
        assert_eq!(clear(&t), [Control::FaderLeft, Control::FaderMiddle, Control::FaderRight]);
        // One that is used shows as well.
        t.send(Kind::Key { code: code::SPACE, down: true });
        t.wait(1.0);
        assert_eq!(clear(&t), [Control::FaderLeft, Control::FaderMiddle, Control::FaderRight, Control::Euphoria]);
        t.send(Kind::Key { code: code::SPACE, down: false });
        t.tap(0x28, Some(Button::Down));
        t.wait(1.0);
        assert_eq!(clear(&t), Control::ALL);
    }

    #[test]
    fn the_middle_of_the_crossfader_comes_and_goes() {
        let mut t = Test::new();
        let (middle, left) = (place(Control::FaderMiddle), place(Control::FaderLeft));
        t.1.select(&mut t.0, Focus::Control(middle));
        for _ in 0..3 {
            t.tap(0x28, Some(Button::Down));
        }
        assert_eq!(t.1.focus, Focus::Choice(2));
        t.tap(0x27, Some(Button::Right));
        t.wait(1.0);
        assert_eq!(t.0.settings.input.fader_keys, FaderKeys::Two);
        assert_eq!(t.0.settings.input.code(Control::Euphoria), Some(b'W'));
        assert!(t.1.cables.iter().enumerate().all(|(i, c)| matches!(c.plug, Plug::In) == (i != middle)));
        // It cannot be reached by key or pointer.
        for _ in 0..3 {
            t.tap(0x26, Some(Button::Up));
        }
        assert_eq!(t.1.focus, Focus::Control(left));
        t.tap(0x27, Some(Button::Right));
        assert_eq!(t.1.focus, Focus::Control(place(Control::FaderRight)));
        let at = vec2(JACKS[middle] - 5.0, TEST_ROW);
        assert_eq!(t.1.control_at(at), Some(left));
        // And back again.
        let old = t.0.settings.input.clone();
        t.1.adjust(&mut t.0, Choice::Fader, -1.0);
        assert_ne!(t.0.settings.input, old);
        t.wait(1.0);
        assert_eq!(t.0.settings.input, InputConfig::default());
        assert!(t.1.cables.iter().all(|c| matches!(c.plug, Plug::In)));
        assert_eq!(t.1.control_at(at), Some(middle));
    }

    #[test]
    fn the_speed_of_the_mouse_gets_to_both_ends() {
        let mut v = 1.0;
        for _ in 0..100 {
            v = faster(v, 1.0);
        }
        assert_eq!(v, Mouse::MOST);
        for _ in 0..100 {
            v = faster(v, -1.0);
        }
        assert_eq!(v, Mouse::LEAST);
        let round = |v: f32| (v * 100.0).round();
        assert_eq!([faster(1.0, 1.0), faster(1.0, -1.0), faster(0.95, 1.0)].map(round), [110.0, 95.0, 100.0]);
    }
}
