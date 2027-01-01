use crate::devices::{Deck, Keys, Mouse, Pads};
use crate::keyboard::{FaderKeys, Hands, Key, code};
use crate::pad::Profile;
use crate::ps3::OpenError;
use crate::rub::{Lean, Rub};
use crate::{Calibration, Control, Decoder, Event, KeyMap, Kind, RawPad, Source, keyboard};
use djc_core::FaderPos;
use djc_platform::{PreciseTimer, host_time};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const XBOX_SLOTS: usize = 4;
/// Slot number for the deck in PS3 mode, after the XInput ones.
pub const PS3_SLOT: u8 = XBOX_SLOTS as u8;
const SLOTS: usize = XBOX_SLOTS + 1;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    pub calibration: Calibration,
    /// The platter is turned around, with the buttons on the right.
    pub flipped: bool,
    pub bindings: KeyMap,
    pub mouse: keyboard::Mouse,
    pub fader_keys: FaderKeys,
}

impl InputConfig {
    /// The key of a control, if there is such a control now.
    pub fn code(&self, control: Control) -> Option<u8> {
        self.bindings.code(control).filter(|_| control.used(self.fader_keys))
    }

    /// What is on a key now.
    pub fn control(&self, code: u8) -> Option<Control> {
        self.bindings.control(code).filter(|c| c.used(self.fader_keys))
    }

    /// Whether the player put anything on another key.
    pub fn own_keys(&self) -> bool {
        let mut first = Self::default();
        first.set_fader_keys(self.fader_keys);
        self.bindings != first.bindings
    }

    /// Also moves the keys that depend on it.
    pub fn set_fader_keys(&mut self, style: FaderKeys) {
        self.fader_keys = style;
        self.bindings.restyle(style);
    }
}

/// Live state for the input test screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    /// One bit per connected slot.
    pub connected: u8,
    /// A deck in PS3 mode is there, but another program has it open.
    pub busy: bool,
    /// A deck in PS3 mode is there, but the system does not let the player use it.
    pub denied: bool,
    /// The slot whose buttons were pressed last.
    pub active: Option<u8>,
    /// Connected original Xbox 360 decks, by slot.
    pub xbox_decks: u8,
    pub raw: RawPad,
    /// Reads per second. In PS3 mode, reports received per second.
    pub poll_hz: f32,
    /// Changed states per second.
    pub packet_hz: f32,
}

struct Shared {
    pads: Pads,
    stop: AtomicBool,
    focused: AtomicBool,
    /// [`Hands`]
    hands: AtomicU8,
    connected: AtomicU8,
    /// Connected slots that are ordinary gamepads.
    gamepads: AtomicU8,
    xbox_decks: AtomicU8,
    busy: AtomicBool,
    denied: AtomicBool,
    snapshot: Mutex<Snapshot>,
    config: Mutex<(u32, InputConfig)>,
}

pub struct InputSystem {
    events: rtrb::Consumer<Event>,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl InputSystem {
    pub fn new(config: InputConfig) -> Self {
        let (tx, events) = rtrb::RingBuffer::new(8192);
        let shared = Arc::new(Shared {
            pads: Pads::new(),
            stop: false.into(),
            focused: true.into(),
            hands: 0.into(),
            connected: 0.into(),
            gamepads: 0.into(),
            xbox_decks: 0.into(),
            busy: false.into(),
            denied: false.into(),
            snapshot: Default::default(),
            config: Mutex::new((1, config)),
        });
        let (reports, ps3) = rtrb::RingBuffer::new(256);
        let (a, b, c) = (shared.clone(), shared.clone(), shared.clone());
        let threads = vec![
            std::thread::Builder::new()
                .name("input".into())
                .spawn(move || poll(tx, ps3, &a))
                .expect("could not start the input thread"),
            std::thread::Builder::new()
                .name("input-scan".into())
                .spawn(move || scan(&b))
                .expect("could not start the input scan thread"),
            std::thread::Builder::new()
                .name("input-ps3".into())
                .spawn(move || read_ps3(reports, &c))
                .expect("could not start the PS3 input thread"),
        ];
        Self { events, shared, threads }
    }

    /// Nearly in time order: a PS3 report can be a millisecond or so older than the event before it.
    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop().ok()
    }
    /// Keys are polled system-wide, so they are ignored without focus.
    pub fn set_focused(&self, focused: bool) {
        self.shared.focused.store(focused, Ordering::Relaxed);
    }
    /// What keyboard and mouse are used for from now on. A key that is held keeps its meaning.
    pub fn set_hands(&self, hands: Hands) {
        self.shared.hands.store(hands as u8, Ordering::Relaxed);
    }
    pub fn snapshot(&self) -> Snapshot {
        *self.shared.snapshot.lock().unwrap()
    }
    pub fn configure(&self, config: InputConfig) {
        let mut c = self.shared.config.lock().unwrap();
        *c = (c.0 + 1, config);
    }
}

impl Drop for InputSystem {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            _ = t.join();
        }
    }
}

impl Shared {
    fn set_profile(&self, slot: usize, profile: Profile) {
        let bit = 1 << slot;
        for (mask, kind) in [(&self.gamepads, Profile::Gamepad), (&self.xbox_decks, Profile::Xbox360)] {
            if profile == kind {
                mask.fetch_or(bit, Ordering::Relaxed);
            } else {
                mask.fetch_and(!bit, Ordering::Relaxed);
            }
        }
    }

    fn profile(&self, slot: usize) -> Profile {
        if self.xbox_decks.load(Ordering::Relaxed) & (1 << slot) != 0 {
            Profile::Xbox360
        } else if self.gamepads.load(Ordering::Relaxed) & (1 << slot) != 0 {
            Profile::Gamepad
        } else {
            Profile::Deck
        }
    }
}

/// Looking for new controllers can take milliseconds, so it has its own thread.
fn scan(shared: &Shared) {
    while !shared.stop.load(Ordering::Relaxed) {
        for slot in 0..XBOX_SLOTS {
            if shared.connected.load(Ordering::Relaxed) & (1 << slot) == 0
                && let Some(profile) = shared.pads.find(slot)
            {
                shared.set_profile(slot, profile);
                shared.connected.fetch_or(1 << slot, Ordering::Release);
            }
        }
        rest(shared);
    }
}

/// Sleeps for a second, or less when the game is closing.
fn rest(shared: &Shared) {
    for _ in 0..10 {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Host time and reading. `None` when the deck was unplugged.
type Report = (f64, Option<RawPad>);

/// Thread for PS3 mode: opens the deck and passes on its reports, stamped as they arrive.
fn read_ps3(mut tx: rtrb::Producer<Report>, shared: &Shared) {
    djc_platform::boost_input_thread();
    let mut problem = None;
    while !shared.stop.load(Ordering::Relaxed) {
        let deck = match Deck::open() {
            Ok(deck) => deck,
            Err(e) => {
                shared.busy.store(e == OpenError::Busy, Ordering::Relaxed);
                shared.denied.store(e == OpenError::Denied, Ordering::Relaxed);
                if e != OpenError::Missing && problem.as_ref() != Some(&e) {
                    log::warn!("could not open the turntable in PS3 mode: {e:?}");
                }
                problem = Some(e);
                rest(shared);
                continue;
            }
        };
        log::info!("reading the turntable in PS3 mode");
        shared.busy.store(false, Ordering::Relaxed);
        shared.denied.store(false, Ordering::Relaxed);
        problem = None;
        while !shared.stop.load(Ordering::Relaxed) {
            match deck.read() {
                Ok(Some(raw)) => _ = tx.push((host_time(), Some(raw))),
                Ok(None) => {}
                Err(e) => {
                    log::info!("the turntable stopped answering: {e}");
                    break;
                }
            }
        }
        _ = tx.push((host_time(), None));
        rest(shared);
    }
}

fn poll(mut tx: rtrb::Producer<Event>, mut ps3: rtrb::Consumer<Report>, shared: &Shared) {
    const PERIOD: f64 = 0.001;
    djc_platform::boost_input_thread();
    let timer = PreciseTimer::new();
    let mut pads: [Option<Decoder>; SLOTS] = [const { None }; SLOTS];
    let (mut keys, mut mouse, mut keyboard) = (Keys::new(), Mouse::new(), Keyboard::default());
    let (mut version, mut config) = (0, InputConfig::default());
    let mut snapshot = Snapshot::default();
    let mut ps3_raw = None;
    let (mut polls, mut arrived, mut packets, mut window) = (0u32, 0u32, 0u32, host_time());
    let mut next = host_time();
    while !shared.stop.load(Ordering::Relaxed) {
        if let Ok(c) = shared.config.try_lock()
            && c.0 != version
        {
            (version, config) = (c.0, c.1.clone());
        }
        let mut read = |slot: usize, time: f64, raw: Option<RawPad>| {
            let source = Source::Pad(slot as u8);
            let Some(raw) = raw else {
                let Some(mut d) = pads[slot].take() else { return };
                d.disconnect(time, |e| _ = tx.push(e));
                _ = tx.push(Event { time, source, kind: Kind::Connected(false) });
                snapshot.connected &= !(1 << slot);
                if snapshot.active == Some(slot as u8) {
                    (snapshot.active, snapshot.raw) = (None, RawPad::default());
                }
                return;
            };
            let decoder = pads[slot].get_or_insert_with(|| {
                _ = tx.push(Event { time, source, kind: Kind::Connected(true) });
                snapshot.connected |= 1 << slot;
                Decoder::new(source)
            });
            let changed = decoder.raw() != Some(raw);
            let mut pressed = false;
            decoder.sample(raw, time, &config.calibration.flipped(config.flipped), |e| {
                pressed |= matches!(e.kind, Kind::Button { down: true, .. });
                _ = tx.push(e);
            });
            if pressed || snapshot.active.is_none() {
                snapshot.active = Some(slot as u8);
            }
            if snapshot.active == Some(slot as u8) {
                snapshot.raw = raw;
                packets += changed as u32;
            }
        };
        let connected = shared.connected.load(Ordering::Acquire);
        for slot in (0..XBOX_SLOTS).filter(|s| connected & (1 << s) != 0) {
            let before = shared.profile(slot);
            let raw = shared.pads.read(slot, before).map(|(profile, pad)| {
                if profile != before {
                    shared.set_profile(slot, profile);
                }
                profile.report(pad)
            });
            if raw.is_none() {
                shared.connected.fetch_and(!(1 << slot), Ordering::Relaxed);
            }
            read(slot, host_time(), raw);
        }
        while let Ok((time, raw)) = ps3.pop() {
            arrived += 1;
            ps3_raw = raw;
            read(PS3_SLOT as usize, time, raw);
        }
        // Reports come at about 100 Hz. Repeat the platter speed in between, as in Xbox mode.
        if ps3_raw.is_some_and(|r| r.platter != 0) {
            read(PS3_SLOT as usize, host_time(), ps3_raw);
        }
        let focused = shared.focused.load(Ordering::Relaxed);
        if focused {
            keys.refresh();
        }
        let hands = Hands::from(shared.hands.load(Ordering::Relaxed));
        let moved = mouse.moved();
        let moved = if focused && hands.mouse() { moved } else { Default::default() };
        let down = |code| focused && keys.down(code);
        keyboard.update(&config, hands, host_time(), down, moved, |e| _ = tx.push(e));
        polls += 1;
        let now = host_time();
        if now - window >= 0.5 {
            let reads = if snapshot.active == Some(PS3_SLOT) { arrived } else { polls };
            snapshot.poll_hz = (reads as f64 / (now - window)) as f32;
            snapshot.packet_hz = (packets as f64 / (now - window)) as f32;
            (polls, arrived, packets, window) = (0, 0, 0, now);
        }
        snapshot.xbox_decks = shared.xbox_decks.load(Ordering::Relaxed) & connected & snapshot.connected;
        snapshot.busy = shared.busy.load(Ordering::Relaxed);
        snapshot.denied = shared.denied.load(Ordering::Relaxed);
        if let Ok(mut s) = shared.snapshot.try_lock() {
            *s = snapshot;
        }
        next += PERIOD;
        if next < now {
            next = now;
        }
        timer.sleep(next - now);
    }
}

/// Seconds that a notch of the wheel counts as a key that is held, and the pause after it.
const NOTCH: f64 = 0.024;
const BETWEEN: f64 = 0.008;
/// Notches that are remembered.
const MOST_NOTCHES: i32 = 6;
/// Seconds between reports of the mouse while binding.
const MOUSE_REPEAT: f64 = 0.004;

/// Keyboard and mouse, as a deck.
#[derive(Default)]
struct Keyboard {
    /// The keys that are down, and what they did when they were pressed.
    held: Vec<(u8, Option<Key>)>,
    /// Every key that is down, while they are reported.
    reported: Vec<u8>,
    lean: Lean,
    rub: Rub,
    platter: i32,
    platter_time: f64,
    fader: f32,
    effects: f32,
    effects_time: f64,
    /// Notches of the wheel that are yet to come, positive away from the player. The last one, and when it began.
    notches: i32,
    rolling: i32,
    notch: f64,
    slid: (f32, f32, f64),
}

impl Keyboard {
    /// `moved` is what the mouse did since the last time: right, down, notches.
    fn update(
        &mut self,
        config: &InputConfig,
        hands: Hands,
        time: f64,
        is_down: impl Fn(u8) -> bool,
        moved: (i32, i32, i32),
        mut emit: impl FnMut(Event),
    ) {
        let mut send = |kind| emit(Event { time, source: Source::Keyboard, kind });
        let wheel = self.wheel(time, moved.2);
        let is_down = |code: u8| match code {
            code::WHEEL_UP => wheel > 0,
            code::WHEEL_DOWN => wheel < 0,
            c => is_down(c),
        };
        self.report(hands, time, moved, &is_down, &mut send);

        self.held.retain(|&(code, key)| {
            let down = is_down(code);
            if let (false, Some(Key::Button(button))) = (down, key) {
                send(Kind::Button { button, down: false });
            }
            down
        });
        let mut fader = self.fader;
        for code in config.bindings.watched() {
            if self.held.iter().any(|h| h.0 == code) || !is_down(code) {
                continue;
            }
            let key = config.bindings.find(code, hands, config.fader_keys);
            self.held.push((code, key));
            match key {
                Some(Key::Button(button)) => send(Kind::Button { button, down: true }),
                Some(Key::Fader(side)) => {
                    fader = config.fader_keys.press(fader, side_of(side, config));
                }
                _ => {}
            }
        }
        let (mut aside, mut turn) = (0.0, 0.0);
        for &(code, key) in &self.held {
            match key {
                Some(Key::Fader(side)) => aside += side_of(side, config),
                // A notch is short.
                Some(Key::Effects(way)) => turn += if code::mouse(code) && wheel != 0 { 4.0 * way } else { way },
                _ => {}
            }
        }
        if config.fader_keys == FaderKeys::Hold {
            fader = f32::clamp(aside, -1.0, 1.0);
        }
        let (x, y) = (moved.0 as f32 * config.mouse.sensitivity, moved.1 as f32 * config.mouse.sensitivity);
        let sideways = self.lean.sideways(time, x, y);
        let platter = self.rub.turn(time, config.mouse.forward.of(sideways, x, y));

        if platter != self.platter || (platter != 0 && time - self.platter_time >= 0.004) {
            let dt = if self.platter == 0 { 0.0 } else { (time - self.platter_time) as f32 };
            (self.platter, self.platter_time) = (platter, time);
            send(Kind::Platter { raw: platter, dt });
        }
        if fader != self.fader {
            let delta = fader - self.fader;
            self.fader = fader;
            let zone = if fader < 0.0 {
                FaderPos::Left
            } else if fader > 0.0 {
                FaderPos::Right
            } else {
                FaderPos::Center
            };
            send(Kind::Fader { position: fader, delta, zone });
        }
        if turn != 0.0 && time - self.effects_time > 0.008 {
            let dt = (time - self.effects_time).min(0.02) as f32;
            self.effects_time = time;
            self.effects = (self.effects + turn * dt * 1.5).clamp(-1.0, 1.0);
            send(Kind::Effects(self.effects));
        }
    }

    /// Which way the wheel is held down now, as if it were a key.
    fn wheel(&mut self, time: f64, notches: i32) -> i32 {
        // Turning back does not wait for what is left.
        if notches * self.notches < 0 {
            self.notches = 0;
        }
        self.notches = (self.notches + notches).clamp(-MOST_NOTCHES, MOST_NOTCHES);
        let since = time - self.notch;
        if self.notches != 0 && since >= NOTCH + BETWEEN {
            self.rolling = self.notches.signum();
            self.notches -= self.rolling;
            self.notch = time;
            return self.rolling;
        }
        if since < NOTCH { self.rolling } else { 0 }
    }

    /// Everything as it is, for the screen where keys are chosen.
    fn report(
        &mut self,
        hands: Hands,
        time: f64,
        (x, y, _): (i32, i32, i32),
        is_down: &impl Fn(u8) -> bool,
        send: &mut impl FnMut(Kind),
    ) {
        if hands != Hands::Binding {
            self.reported.clear();
            return;
        }
        for code in code::all() {
            let (was, down) = (self.reported.contains(&code), is_down(code));
            if was != down {
                if down {
                    self.reported.push(code);
                } else {
                    self.reported.retain(|c| *c != code);
                }
                send(Kind::Key { code, down });
            }
        }
        let (a, b, since) = &mut self.slid;
        (*a, *b) = (*a + x as f32, *b + y as f32);
        if (*a, *b) != (0.0, 0.0) && time - *since >= MOUSE_REPEAT {
            send(Kind::Mouse { x: std::mem::take(a), y: std::mem::take(b) });
            *since = time;
        }
    }
}

/// With the deck turned around, left is the other side.
fn side_of(side: f32, config: &InputConfig) -> f32 {
    if config.flipped { 0.0 - side } else { side }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, Forward};

    fn step(
        k: &mut Keyboard,
        config: &InputConfig,
        hands: Hands,
        t: f64,
        keys: &[u8],
        moved: (i32, i32, i32),
    ) -> Vec<Kind> {
        let mut out = vec![];
        k.update(config, hands, t, |c| keys.contains(&c), moved, |e| out.push(e.kind));
        out
    }

    fn button(button: Button, down: bool) -> Kind {
        Kind::Button { button, down }
    }

    #[test]
    fn keyboard_stands_in_for_the_deck() {
        let (mut k, config) = (Keyboard::default(), InputConfig::default());
        let mut step = |t, keys: &[u8]| step(&mut k, &config, Hands::Keys, t, keys, (0, 0, 0));
        assert_eq!(step(1.0, b"A"), vec![button(Button::Green, true)]);
        assert_eq!(step(1.001, b"A"), vec![]);
        assert_eq!(
            step(1.003, b"Q"),
            vec![button(Button::Green, false), Kind::Fader { position: -1.0, delta: -1.0, zone: FaderPos::Left }]
        );
        // The fader stays where it is, and goes all the way at once.
        assert_eq!(step(1.0035, b"Q"), vec![]);
        assert_eq!(step(1.0036, b""), vec![]);
        assert_eq!(step(1.0037, b"E"), vec![Kind::Fader { position: 1.0, delta: 2.0, zone: FaderPos::Right }]);
        // The last key counts, also while others are still down.
        assert_eq!(step(1.0038, b"EW"), vec![Kind::Fader { position: 0.0, delta: -1.0, zone: FaderPos::Center }]);
        assert_eq!(step(1.0039, b"E"), vec![]);
        assert_eq!(step(1.0040, b""), vec![]);
    }

    #[test]
    fn with_two_keys_each_press_is_one_step() {
        let mut config = InputConfig::default();
        config.set_fader_keys(FaderKeys::Two);
        let mut k = Keyboard::default();
        let mut step = |t, keys: &[u8]| step(&mut k, &config, Hands::Keys, t, keys, (0, 0, 0));
        assert_eq!(step(1.0, b"Q"), vec![Kind::Fader { position: -1.0, delta: -1.0, zone: FaderPos::Left }]);
        assert_eq!(step(1.1, b"Q"), vec![], "a held key moves it only once");
        assert_eq!(step(1.2, b"E"), vec![Kind::Fader { position: 0.0, delta: 1.0, zone: FaderPos::Center }]);
        assert_eq!(step(1.3, b"W"), vec![button(Button::Euphoria, true)], "where it was before");
    }

    #[test]
    fn three_keys_are_mirrored_with_the_deck() {
        let config = InputConfig { flipped: true, ..Default::default() };
        let mut k = Keyboard::default();
        let mut to = |t, keys: &[u8]| step(&mut k, &config, Hands::Keys, t, keys, (0, 0, 0));
        assert_eq!(to(1.0, b"Q"), vec![Kind::Fader { position: 1.0, delta: 1.0, zone: FaderPos::Right }]);
        assert_eq!(to(1.1, b"W"), vec![Kind::Fader { position: 0.0, delta: -1.0, zone: FaderPos::Center }]);
        assert_eq!(to(1.2, b"E"), vec![Kind::Fader { position: -1.0, delta: -1.0, zone: FaderPos::Left }]);
    }

    #[test]
    fn a_fader_key_that_is_held_springs_back() {
        let config = InputConfig { fader_keys: FaderKeys::Hold, ..Default::default() };
        let mut k = Keyboard::default();
        let mut at = |t, keys: &[u8]| {
            step(&mut k, &config, Hands::Keys, t, keys, (0, 0, 0)).into_iter().find_map(|k| match k {
                Kind::Fader { zone, .. } => Some(zone),
                _ => None,
            })
        };
        assert_eq!(at(1.0, b"Q"), Some(FaderPos::Left));
        assert_eq!(at(1.1, b"Q"), None);
        assert_eq!(at(1.2, b"QE"), Some(FaderPos::Center));
        assert_eq!(at(1.3, b"E"), Some(FaderPos::Right));
        assert_eq!(at(1.4, b""), Some(FaderPos::Center));
    }

    #[test]
    fn the_mouse_turns_the_platter_only_in_a_song() {
        let turned = |config: &InputConfig, hands, x, y| {
            let mut k = Keyboard::default();
            let all: Vec<Kind> =
                (0..100).flat_map(|i| step(&mut k, config, hands, 1.0 + i as f64 * 0.001, &[], (x, y, 0))).collect();
            all.iter().map(|k| if let Kind::Platter { raw, .. } = k { *raw } else { 0 }).sum::<i32>().signum()
        };
        let mut config = InputConfig::default();
        for forward in Forward::ALL {
            config.mouse.forward = forward;
            let (up, right) = (if forward.up() { 1 } else { -1 }, if forward.right() { 1 } else { -1 });
            for way in [1, -1] {
                assert_eq!(turned(&config, Hands::KeysAndMouse, 0, -5 * way), up * way, "{forward:?}");
                assert_eq!(turned(&config, Hands::KeysAndMouse, 5 * way, 0), right * way, "{forward:?}");
                // The hand goes a bit askew.
                assert_eq!(turned(&config, Hands::KeysAndMouse, 5 * way, 2), right * way, "{forward:?}");
            }
        }
        // The thread leaves out the movement where the mouse is a pointer.
        assert!(!Hands::Menu.mouse() && !Hands::Keys.mouse());
    }

    #[test]
    fn a_key_keeps_its_meaning_until_it_goes_up() {
        let (mut k, mut config) = (Keyboard::default(), InputConfig::default());
        config.bindings.put(Control::Green, code::LEFT_BUTTON);
        config.bindings.put(Control::Red, 0x25);
        let click = [code::LEFT_BUTTON];
        assert_eq!(step(&mut k, &config, Hands::Menu, 1.0, &click, (0, 0, 0)), vec![]);
        // The click that started the song is not a note in it.
        assert_eq!(step(&mut k, &config, Hands::KeysAndMouse, 1.1, &click, (0, 0, 0)), vec![]);
        assert_eq!(step(&mut k, &config, Hands::KeysAndMouse, 1.2, &[], (0, 0, 0)), vec![]);
        let play = |k: &mut Keyboard, t, keys: &[u8]| step(k, &config, Hands::KeysAndMouse, t, keys, (0, 0, 0));
        assert_eq!(play(&mut k, 1.3, &click), vec![button(Button::Green, true)]);
        assert_eq!(play(&mut k, 1.4, &[0x25]), vec![button(Button::Green, false), button(Button::Red, true)]);
        // The song was paused meanwhile.
        assert_eq!(step(&mut k, &config, Hands::Menu, 1.5, &[], (0, 0, 0)), vec![button(Button::Red, false)]);
        assert_eq!(step(&mut k, &config, Hands::Menu, 1.6, &[0x25], (0, 0, 0)), vec![button(Button::Left, true)]);
    }

    #[test]
    fn every_notch_of_the_wheel_is_one_press() {
        let (mut k, mut config) = (Keyboard::default(), InputConfig::default());
        config.bindings.put(Control::Red, code::WHEEL_UP);
        let mut presses = 0;
        for ms in 0..400 {
            let notches = if ms == 20 { 2 } else { (ms == 30) as i32 };
            for kind in step(&mut k, &config, Hands::KeysAndMouse, 1.0 + ms as f64 * 0.001, &[], (0, 0, notches)) {
                presses += (kind == button(Button::Red, true)) as u32;
            }
        }
        assert_eq!(presses, 3);
    }

    #[test]
    fn binding_reports_every_key() {
        let (mut k, config) = (Keyboard::default(), InputConfig::default());
        let mut step = |t, keys: &[u8], moved| step(&mut k, &config, Hands::Binding, t, keys, moved);
        assert_eq!(step(1.0, b"P", (0, 0, 0)), vec![Kind::Key { code: b'P', down: true }]);
        assert_eq!(
            step(1.1, &[0x0d], (3, 0, 0)),
            vec![
                Kind::Key { code: 0x0d, down: true },
                Kind::Key { code: b'P', down: false },
                Kind::Mouse { x: 3.0, y: 0.0 },
                button(Button::Confirm, true),
            ]
        );
    }

    #[test]
    fn a_whole_chart_can_be_played_with_keys_and_mouse() {
        FaderKeys::ALL[..2].iter().for_each(|&style| play_with_mouse(style, |forward| (0, -8 * forward)));
    }

    #[test]
    fn a_whole_chart_can_be_played_sideways() {
        play_with_mouse(FaderKeys::Three, |forward| (8 * forward, 2));
    }

    /// Notes, holds, all kinds of scratches and crossfades, with nothing but keys and raw steps of a mouse. `rub` is
    /// what it does in a millisecond to turn the platter forward by 1 or back by -1.
    fn play_with_mouse(style: FaderKeys, rub: impl Fn(i32) -> (i32, i32)) {
        use djc_core::*;
        let note = |beat, lane, kind| Note { tick: beat * PPQ, lane, kind };
        let scratch = |dir, parts| NoteKind::Scratch { len: 2 * PPQ, step: PPQ / parts, dir };
        let mut notes: Vec<_> =
            (0..12).map(|i| note(i, [Lane::Green, Lane::Red, Lane::Blue][i as usize % 3], NoteKind::Tap)).collect();
        notes.extend([
            note(13, Lane::Red, NoteKind::Hold { len: PPQ }),
            note(16, Lane::Blue, scratch(ScratchDir::Any, 4)),
            note(20, Lane::Green, scratch(ScratchDir::Up, 2)),
            note(24, Lane::Blue, scratch(ScratchDir::Down, 2)),
            note(28, Lane::Green, NoteKind::SlowScratch { len: 2 * PPQ, dir: ScratchDir::Down }),
        ]);
        let fader = [(3, FaderPos::Left), (6, FaderPos::Right), (9, FaderPos::Center)];
        let fader = fader.map(|(beat, pos)| FaderChange { tick: beat * PPQ, pos }).into();
        let mut chart = Chart { notes, fader, ..Default::default() };
        chart.normalize();
        let chart: Arc<Compiled> = chart.compile(&TempoMap::constant(120.0, 1.0)).unwrap().into();

        let mut session = Session::new(chart.clone(), Rules::default());
        let (mut keys, mut hand, mut config) = (Keyboard::default(), crate::Hand::default(), InputConfig::default());
        config.set_fader_keys(style);
        let mut plan = perfect_run(&chart).into_iter().peekable();
        let (mut held, mut tapped, mut side) = (vec![], vec![], 0);
        // Every stroke is a push of a tenth of a second, as one that goes on is still the same.
        let (mut speed, mut since) = (0, 0);
        for ms in 0..20_000 {
            let now = ms as f64 / 1000.0;
            while let Some(i) = plan.next_if(|i| i.time <= now) {
                match i.action {
                    Action::Down(lane) => held.push(b"ASD"[lane.index()]),
                    Action::Up(lane) => {
                        held.retain(|k| *k != b"ASD"[lane.index()]);
                        speed = 0;
                    }
                    Action::Motion(m) => (speed, since) = (m.signum(), ms),
                    Action::Fader(pos) => {
                        let to = pos as i32 - 1;
                        if style == FaderKeys::Three {
                            tapped.push((b"QWE"[pos as usize], ms));
                        } else {
                            // One press for each step, the second one a moment later.
                            let key = if to < side { b'Q' } else { b'E' };
                            tapped.extend((0..(to - side).abs()).map(|n| (key, ms + 40 * n)));
                        }
                        side = to;
                    }
                    _ => {}
                }
            }
            let down = |c: u8| held.contains(&c) || tapped.iter().any(|t| t.0 == c && (t.1..t.1 + 20).contains(&ms));
            // A mouse that reports 1000 times a second, pushed at half a meter per second or so.
            let mut events = vec![];
            let (x, y) = if speed == 0 || ms - since > 100 { (0, 0) } else { rub(speed) };
            keys.update(&config, Hands::KeysAndMouse, now, down, (x, y, 0), |e| events.push(e));
            for e in events {
                let action = match e.kind {
                    Kind::Button { button, down } => {
                        let lanes =
                            [(Button::Green, Lane::Green), (Button::Red, Lane::Red), (Button::Blue, Lane::Blue)];
                        let lane = lanes.into_iter().find(|l| l.0 == button).unwrap().1;
                        if down { Action::Down(lane) } else { Action::Up(lane) }
                    }
                    Kind::Platter { raw, .. } => match hand.read(raw, e.time) {
                        0 if raw != 0 => continue,
                        turned => Action::Motion(turned),
                    },
                    Kind::Fader { zone, .. } => Action::Fader(zone),
                    _ => continue,
                };
                session.input(Input { time: e.time, action });
            }
            session.advance(now);
        }
        let stats = session.stats();
        assert_eq!((stats.notes_hit, stats.fades_hit), (stats.notes_total, stats.fades_total), "{stats:?}");
        assert_eq!(stats.notes_total, 17);
    }
}
