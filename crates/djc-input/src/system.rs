use crate::keyboard::Key;
use crate::ps3::{Deck, OpenError};
use crate::{Calibration, Decoder, Event, KeyMap, Kind, RawPad, Source};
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
    pub keys: KeyMap,
}

/// Live state for the input test screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    /// One bit per connected slot.
    pub connected: u8,
    /// A deck in PS3 mode is there, but another program has it open.
    pub busy: bool,
    /// The slot whose buttons were pressed last.
    pub active: Option<u8>,
    pub raw: RawPad,
    /// Reads per second. In PS3 mode, reports received per second.
    pub poll_hz: f32,
    /// Changed states per second.
    pub packet_hz: f32,
}

struct Shared {
    stop: AtomicBool,
    focused: AtomicBool,
    connected: AtomicU8,
    /// Connected slots that are ordinary gamepads.
    gamepads: AtomicU8,
    busy: AtomicBool,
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
            stop: false.into(),
            focused: true.into(),
            connected: 0.into(),
            gamepads: 0.into(),
            busy: false.into(),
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

/// XInput can take milliseconds for an empty slot, so new controllers are looked for on this thread.
fn scan(shared: &Shared) {
    while !shared.stop.load(Ordering::Relaxed) {
        for slot in 0..XBOX_SLOTS as u32 {
            if shared.connected.load(Ordering::Relaxed) & (1 << slot) == 0 && read_pad(slot).is_some() {
                let bit = 1 << slot;
                if is_gamepad(slot) {
                    log::info!("controller {} is a gamepad: only its buttons are used", slot + 1);
                    shared.gamepads.fetch_or(bit, Ordering::Relaxed);
                } else {
                    shared.gamepads.fetch_and(!bit, Ordering::Relaxed);
                }
                shared.connected.fetch_or(bit, Ordering::Release);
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
    let mut keyboard = Keyboard::default();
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
        let gamepads = shared.gamepads.load(Ordering::Relaxed);
        for slot in (0..XBOX_SLOTS).filter(|s| connected & (1 << s) != 0) {
            let mut raw = read_pad(slot as u32);
            if gamepads & (1 << slot) != 0
                && let Some(r) = &mut raw
            {
                // Sticks at rest are never quite at zero, which would turn the platter.
                (r.platter, r.effects, r.fader) = (0, 0, 0);
            }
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
        keyboard.poll(&config.keys, config.flipped, shared.focused.load(Ordering::Relaxed), |e| _ = tx.push(e));
        polls += 1;
        let now = host_time();
        if now - window >= 0.5 {
            let reads = if snapshot.active == Some(PS3_SLOT) { arrived } else { polls };
            snapshot.poll_hz = (reads as f64 / (now - window)) as f32;
            snapshot.packet_hz = (packets as f64 / (now - window)) as f32;
            (polls, arrived, packets, window) = (0, 0, 0, now);
        }
        snapshot.busy = shared.busy.load(Ordering::Relaxed);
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

#[derive(Default)]
struct Keyboard {
    down: Vec<bool>,
    platter: i32,
    platter_time: f64,
    fader: f32,
    effects: f32,
    effects_time: f64,
}

impl Keyboard {
    fn poll(&mut self, map: &KeyMap, flipped: bool, focused: bool, emit: impl FnMut(Event)) {
        self.update(map, flipped, host_time(), |code| focused && key_down(code), emit);
    }

    fn update(
        &mut self,
        map: &KeyMap,
        flipped: bool,
        time: f64,
        is_down: impl Fn(u8) -> bool,
        mut emit: impl FnMut(Event),
    ) {
        let mut send = |kind| emit(Event { time, source: Source::Keyboard, kind });
        self.down.resize(map.0.len(), false);
        let (mut platter, mut fader, mut turn) = (0, self.fader, 0.0);
        for (was, &(code, key)) in self.down.iter_mut().zip(&map.0) {
            let down = is_down(code);
            match key {
                Key::Button(button) if down != *was => send(Kind::Button { button, down }),
                Key::Platter(speed) if down => platter += speed,
                Key::Fader(side) if down && !*was => {
                    fader = (fader + if flipped { -side } else { side }).clamp(-1.0, 1.0)
                }
                Key::Effects(direction) if down => turn += direction,
                _ => {}
            }
            *was = down;
        }
        if platter != self.platter || (platter != 0 && time - self.platter_time >= 0.004) {
            let dt = if self.platter == 0 { 0.0 } else { (time - self.platter_time) as f32 };
            (self.platter, self.platter_time) = (platter, time);
            send(Kind::Platter { raw: platter, dt });
        }
        if fader != self.fader {
            self.fader = fader;
            let zone = if fader < 0.0 {
                FaderPos::Left
            } else if fader > 0.0 {
                FaderPos::Right
            } else {
                FaderPos::Center
            };
            send(Kind::Fader { position: fader, zone });
        }
        if turn != 0.0 && time - self.effects_time > 0.008 {
            let dt = (time - self.effects_time).min(0.02) as f32;
            self.effects_time = time;
            self.effects = (self.effects + turn * dt * 1.5).clamp(-1.0, 1.0);
            send(Kind::Effects(self.effects));
        }
    }
}

fn read_pad(slot: u32) -> Option<RawPad> {
    use windows::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    let mut s = XINPUT_STATE::default();
    // 0 is ERROR_SUCCESS.
    (unsafe { XInputGetState(slot, &mut s) } == 0).then_some(RawPad {
        packet: s.dwPacketNumber,
        buttons: s.Gamepad.wButtons.0,
        platter: s.Gamepad.sThumbLX,
        effects: s.Gamepad.sThumbRX,
        fader: s.Gamepad.sThumbRY,
    })
}

/// Turntables report a subtype of their own.
fn is_gamepad(slot: u32) -> bool {
    use windows::Win32::UI::Input::XboxController::{
        XINPUT_CAPABILITIES, XINPUT_DEVSUBTYPE_GAMEPAD, XINPUT_FLAG, XInputGetCapabilities,
    };
    let mut c = XINPUT_CAPABILITIES::default();
    (unsafe { XInputGetCapabilities(slot, XINPUT_FLAG(0), &mut c) }) == 0 && c.SubType == XINPUT_DEVSUBTYPE_GAMEPAD
}

fn key_down(code: u8) -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(code as i32) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Button;

    #[test]
    fn keyboard_stands_in_for_the_deck() {
        let (mut k, map) = (Keyboard::default(), KeyMap::default());
        let mut step = |t: f64, keys: &[u8]| {
            let mut out = vec![];
            k.update(&map, false, t, |c| keys.contains(&c), |e| out.push(e.kind));
            out
        };
        assert_eq!(step(0.0, b"A"), vec![Kind::Button { button: Button::Green, down: true }]);
        assert_eq!(step(0.001, b"A"), vec![]);
        assert_eq!(step(0.002, b"AK"), vec![Kind::Platter { raw: 6, dt: 0.0 }]);
        assert_eq!(
            step(0.003, b"QK"),
            vec![
                Kind::Button { button: Button::Green, down: false },
                Kind::Fader { position: -1.0, zone: FaderPos::Left }
            ]
        );
        // The fader stays where it is, and a held key moves it only once.
        assert_eq!(step(0.0035, b"QK"), vec![]);
        assert_eq!(step(0.0036, b"K"), vec![]);
        assert_eq!(step(0.0037, b"EK"), vec![Kind::Fader { position: 0.0, zone: FaderPos::Center }]);
        // As when the window loses focus.
        let released = step(0.004, b"");
        assert!(released.contains(&Kind::Platter {
            raw: 0,
            dt: released.iter().find_map(|k| if let Kind::Platter { dt, .. } = k { Some(*dt) } else { None }).unwrap()
        }));
    }
}
