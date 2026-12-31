//! The screen stack and what all screens share.

use crate::settings::Settings;
use crate::sfx::Sfx;
use crate::street::Street;
use crate::theme;
use crate::tune::Tune;
use anyhow::Context;
use djc_audio::{AudioEngine, Backend, Clip, Music};
use djc_core::FaderPos;
use djc_gfx::{Shift, Style};
use djc_input::{Button, Event, Hands, InputSystem, Kind, Snapshot};
use djc_jobs::update::{Release, Updates};
use djc_platform::host_time;
use djc_song::{Library, Progress, ScoreBook, Song, Source};
use djc_ui::{Align, Canvas, Desk, Face, Fonts, Vec2, rgb, vec2};
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

pub struct Cx {
    pub root: PathBuf,
    pub settings: Settings,
    pub audio: AudioEngine,
    pub input: InputSystem,
    /// Last reported crossfader position. Only reported when it moves.
    pub fader: FaderPos,
    /// The same for each device.
    faders: [FaderPos; DEVICES],
    /// Last controller used to operate a menu. None shows PC prompts.
    pub controller: Option<u8>,
    /// Mouse, keys and typing, for screens that use them. Only valid while drawing.
    pub desk: Desk,
    /// Window handle, the owner of file dialogs.
    pub window: isize,
    pub library: Library,
    pub scores: ScoreBook,
    /// Stars of the campaigns.
    pub progress: Progress,
    pub fonts: Fonts,
    pub sfx: Sfx,
    /// Menu music.
    pub tune: Tune,
    /// Sounds played so far, to vary their pitch.
    played: u32,
    /// Camera of the menu background.
    pub street: Street,
    /// Seconds since launch, for idle animation.
    pub clock: f32,
    /// Smoothed seconds per frame.
    pub frame_time: f32,
    /// Width of a canvas unit in pixels divided by its height. Round things scale x by the inverse.
    pub stretch: f32,
    /// Set when display settings changed and the window has to follow.
    pub display_changed: bool,
    updates: Updates,
    /// Frames are being captured: nothing may depend on real time or devices.
    pub offline: bool,
    /// Songs that were played to the end, for the campaign to pick up.
    pub finished: Vec<Finished>,
}

/// A song that was played to the end.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub song: String,
    pub difficulty: djc_core::Difficulty,
    pub stars: u32,
    /// Only for battles.
    pub won: Option<bool>,
}

/// Every slot of a controller, and the keyboard.
const DEVICES: usize = djc_input::PS3_SLOT as usize + 2;

fn device(source: djc_input::Source) -> usize {
    match source {
        djc_input::Source::Pad(slot) => usize::from(slot).min(DEVICES - 2),
        djc_input::Source::Keyboard => DEVICES - 1,
    }
}

/// Menu actions, from any device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    /// Blue button.
    Alt,
    Euphoria,
    Start,
    Select,
}

/// Change to the screen stack.
pub enum Go {
    Stay,
    Push(Box<dyn Screen>),
    Replace(Box<dyn Screen>),
    Pop,
    Quit,
}

pub trait Screen {
    /// Menu actions. Not called while [`Screen::raw`] is true.
    fn nav(&mut self, _cx: &mut Cx, _nav: Nav) -> Go {
        Go::Stay
    }
    /// Every device event, before menu actions are derived from it.
    fn input(&mut self, _cx: &mut Cx, _e: &Event) -> Go {
        Go::Stay
    }
    /// The screen handles buttons itself.
    fn raw(&self) -> bool {
        false
    }
    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go;
    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas);
    /// What keyboard and mouse are used for.
    fn hands(&self, _cx: &Cx) -> Hands {
        Hands::Menu
    }
    /// Part of playing a song. Gets a different transition than menus.
    fn song(&self) -> bool {
        false
    }
    /// Turns the menu music off.
    fn quiet(&self) -> bool {
        self.song()
    }
    /// Works like a desktop program: the pointer always shows.
    fn desktop(&self) -> bool {
        false
    }
    /// The player closed the window. Returning false keeps it open, to ask about unsaved work.
    fn close(&mut self, _cx: &mut Cx) -> bool {
        true
    }
    /// The screen above was closed.
    fn resume(&mut self, _cx: &mut Cx) {}
    /// The window lost focus.
    fn suspend(&mut self, _cx: &mut Cx) {}
}

/// Audio decoded in the background.
pub struct Loading {
    result: Receiver<anyhow::Result<Music>>,
    _wanted: Arc<()>,
}

impl std::ops::Deref for Loading {
    type Target = Receiver<anyhow::Result<Music>>;
    fn deref(&self) -> &Self::Target {
        &self.result
    }
}

pub fn load_music(song: &Song, difficulty: Option<djc_core::Difficulty>, rate: u32) -> Loading {
    if !song.on_disc() {
        return load_stems(song.stems(), song.file.gain, rate);
    }
    let (tx, result) = std::sync::mpsc::channel();
    let token = Arc::new(());
    let wanted = Arc::downgrade(&token);
    let song = song.clone();
    std::thread::spawn(move || {
        let load = || {
            let samples = difficulty.map(|d| song.disc_samples(d)).transpose()?.flatten();
            let preview = difficulty.is_none().then_some(song.file.preview);
            djc_jobs::disc_music(song.stems(), samples, song.file.gain, song.disc_padding(), rate, preview, &|| {
                wanted.strong_count() > 0
            })
        };
        _ = tx.send(load());
    });
    Loading { result, _wanted: token }
}

fn clip(source: &Source) -> anyhow::Result<Clip> {
    match source {
        Source::Disk(path) => Clip::load(path),
        Source::Disc { .. } => anyhow::bail!("disc stems must be loaded together"),
        Source::Packed(..) => {
            Clip::decode(source.read()?, source.path().extension().and_then(|e| e.to_str()).unwrap_or_default())
        }
    }
}

/// Decodes the stems in parallel and converts them to the output rate.
pub fn load_stems(stems: [Option<Source>; 4], gain: f32, rate: u32) -> Loading {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let load = || {
            std::thread::scope(|s| {
                let jobs = stems.each_ref().map(|p| {
                    p.as_ref().map(|p| {
                        s.spawn(move || {
                            clip(p)
                                .map(|c| Arc::new(c.resampled(rate)))
                                .with_context(|| format!("could not load {}", p.path().display()))
                        })
                    })
                });
                let mut stems: [Option<Arc<Clip>>; 4] = Default::default();
                for (stem, job) in stems.iter_mut().zip(jobs) {
                    if let Some(job) = job {
                        *stem = Some(job.join().map_err(|_| anyhow::anyhow!("the audio decoder crashed"))??);
                    }
                }
                Ok(Music { stems, gain, live: None, around: None })
            })
        };
        _ = tx.send(load());
    });
    Loading { result: rx, _wanted: Arc::new(()) }
}

impl Cx {
    pub fn new(root: &Path, offline: bool) -> anyhow::Result<Self> {
        let settings = if offline { Settings::default() } else { Settings::load(&root.join("userdata/settings.json")) };
        let mut audio = AudioEngine::new(if offline { Backend::Silent } else { settings.backend() });
        audio.volumes(settings.master, settings.music, settings.sfx);
        let sfx = Sfx::load(root, audio.sample_rate());
        let tune = if offline { Tune::default() } else { Tune::load(root, audio.sample_rate()) };
        let library = Library::for_game(&root.join("songs"));
        let mut fonts = theme::fonts(root)?;
        let mut text: String = (' '..='~').chain("‘’“”…é×".chars()).chain(djc_ui::icon::ALL).collect();
        for s in &library.songs {
            text += &s.file.title();
            text += &s.file.artist();
        }
        for c in &library.campaigns {
            let sets = c.sets().flat_map(|(club, set, _)| [Some(&club.name), Some(&set.name), set.opponent.as_ref()]);
            sets.flatten().for_each(|name| text += &(name.to_uppercase() + name));
        }
        fonts.prepare(&text);
        Ok(Self {
            input: InputSystem::new(settings.input.clone()),
            fader: FaderPos::Center,
            faders: [FaderPos::Center; DEVICES],
            finished: vec![],
            controller: None,
            desk: Desk::default(),
            window: 0,
            library,
            scores: ScoreBook::open(&root.join("userdata/scores.json")),
            progress: Progress::open(&root.join("userdata/campaign.json")),
            fonts,
            root: root.into(),
            settings,
            audio,
            sfx,
            tune,
            played: 0,
            street: Street::new(offline),
            clock: 0.0,
            frame_time: 1.0 / 120.0,
            stretch: 1.0,
            display_changed: false,
            updates: Updates::default(),
            offline,
        })
    }

    pub fn fader_of(&self, source: djc_input::Source) -> FaderPos {
        self.faders[device(source)]
    }

    pub fn play_sfx(&mut self, pick: impl Fn(&Sfx) -> &Arc<Clip>) {
        // Vary the pitch, so repeated sounds do not all sound the same.
        self.played = self.played.wrapping_add(1);
        let rate = 0.965 + 0.07 * (self.played as f32 * 0.618).fract();
        self.audio.sfx(pick(&self.sfx), 1.0, 0.0, rate);
    }

    /// Plays the sound of a game event, if it has one.
    pub fn play_event(&mut self, e: &djc_core::Event) {
        if let Some(clip) = self.sfx.of(e) {
            self.audio.sfx(clip, 1.0, 0.0, 1.0);
        }
    }

    /// Looks for a new version in the background, unless the player does not want that. Only builds for players do.
    pub fn look_for_updates(&self) {
        if crate::FOR_PLAYERS && !self.offline && self.settings.updates {
            self.updates.look(&self.root, crate::VERSION);
        }
    }

    /// The new version, if there is one.
    pub fn update(&self) -> Option<&Release> {
        self.updates.found().filter(|_| self.settings.updates)
    }

    pub fn save_settings(&self) {
        if !self.offline {
            self.settings.save(&self.root.join("userdata/settings.json"));
        }
    }

    /// Reopens the output with the current settings.
    pub fn reopen_audio(&mut self) {
        self.audio = AudioEngine::new(self.settings.backend());
        self.apply_volumes();
        self.sfx = Sfx::load(&self.root, self.audio.sample_rate());
    }

    pub fn apply_volumes(&mut self) {
        let s = &self.settings;
        self.audio.volumes(s.master, s.music, s.sfx);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.input.snapshot()
    }
}

/// Turns device events into menu actions: buttons, held arrows that repeat, and platter turns.
#[derive(Default)]
struct Menus {
    turn: f32,
    held: Option<(Nav, f32)>,
}

/// Platter travel per menu step, in raw speed times seconds.
const STEP: f32 = 0.20;
/// Seconds until an arrow that is held repeats, and between repeats.
pub const REPEAT: (f32, f32) = (0.38, 0.085);

impl Menus {
    fn translate(&mut self, e: &Event) -> Option<Nav> {
        match e.kind {
            Kind::Button { button, down } => {
                let nav = match button {
                    Button::Green | Button::Confirm => Nav::Confirm,
                    Button::Red | Button::Back => Nav::Back,
                    Button::Blue => Nav::Alt,
                    Button::Euphoria => Nav::Euphoria,
                    Button::Start => Nav::Start,
                    Button::Select => Nav::Select,
                    Button::Up => Nav::Up,
                    Button::Down => Nav::Down,
                    Button::Left => Nav::Left,
                    Button::Right => Nav::Right,
                    Button::Rewind => return None,
                };
                let repeats = matches!(nav, Nav::Up | Nav::Down | Nav::Left | Nav::Right);
                if repeats {
                    self.held = down.then_some((nav, REPEAT.0));
                }
                down.then_some(nav)
            }
            Kind::Platter { raw, dt } => {
                // A change of direction starts over, so it responds at once.
                if (raw as f32) * self.turn < 0.0 {
                    self.turn = 0.0;
                }
                self.turn += raw as f32 * dt;
                if self.turn.abs() < STEP {
                    return None;
                }
                let nav = if self.turn > 0.0 { Nav::Down } else { Nav::Up };
                // Carry the remainder, so scrolling is as fast at any report rate.
                self.turn = (self.turn - STEP.copysign(self.turn)) % STEP;
                Some(nav)
            }
            _ => None,
        }
    }

    fn repeat(&mut self, dt: f32) -> Option<Nav> {
        let (nav, left) = self.held.as_mut()?;
        *left -= dt;
        if *left > 0.0 {
            return None;
        }
        *left = REPEAT.1;
        Some(*nav)
    }
}

/// Seconds a change of screens takes.
fn length(style: Style) -> f32 {
    match style {
        Style::Ripple | Style::Ridges => 1.0,
        Style::Flare | Style::Glass => 0.95,
        Style::Crate => 0.80,
        _ => 0.68,
    }
}
/// The changes between menus.
const MENUS: [Style; 6] = [Style::Ripple, Style::Flare, Style::Glass, Style::Crate, Style::Ridges, Style::Roll];

/// Deals [`MENUS`] in random order, all of them before any comes back, and none twice in a row.
#[derive(Default)]
struct Shuffle {
    left: Vec<Style>,
    last: Option<Style>,
}

impl Shuffle {
    fn next(&mut self) -> Style {
        if self.left.is_empty() {
            self.left = MENUS.to_vec();
        }
        let open: Vec<usize> = (0..self.left.len()).filter(|&i| Some(self.left[i]) != self.last).collect();
        // The standard library seeds this hasher at random.
        let dice = RandomState::new().hash_one(self.left.len());
        let style = self.left.swap_remove(open[(dice % open.len() as u64) as usize]);
        self.last = Some(style);
        style
    }
}

/// The part of it that mostly shows the old screen.
const COVERED: f32 = 0.35;

pub struct App {
    pub cx: Cx,
    stack: Vec<Box<dyn Screen>>,
    menus: Menus,
    /// The last change of screens. Here `t` is in seconds, up to its [`length`].
    shift: Shift,
    /// Every change uses this style, for films.
    pub only: Option<Style>,
    between: Shuffle,
    /// The next frame may include a screen's loading time, which must not advance the transition.
    fresh: bool,
    quit: bool,
    focused: bool,
    last: f64,
    /// What the input system was last told.
    hands: Hands,
}

impl App {
    pub fn new(cx: Cx, first: Box<dyn Screen>) -> Self {
        Self {
            cx,
            stack: vec![first],
            menus: Menus::default(),
            shift: Shift { number: 0, t: 1.0, style: Style::Roll, back: false },
            only: None,
            between: Shuffle::default(),
            fresh: false,
            quit: false,
            focused: true,
            last: host_time(),
            hands: Hands::Menu,
        }
    }

    /// Runs one frame. Returns false when the game should close.
    pub fn frame(&mut self, c: &mut Canvas, pixels: (u32, u32)) -> bool {
        let now = host_time();
        let dt = (now - self.last).clamp(0.0, 0.1) as f32;
        self.last = now;
        self.cx.frame_time += (dt - self.cx.frame_time) * 0.05;
        self.cx.audio.update();
        let mut events = vec![];
        while let Some(e) = self.cx.input.next_event() {
            events.push(e);
        }
        self.step(&events, dt);
        self.draw_live(c, pixels, dt);
        !self.quit
    }

    /// Draws with mouse and keyboard connected: controls react while they are being drawn.
    fn draw_live(&mut self, c: &mut Canvas, pixels: (u32, u32), dt: f32) {
        if self.covered() {
            self.cx.desk.clear();
        }
        self.cx.desk.begin_frame();
        self.draw(c, pixels);
        self.cx.desk.end_frame(dt);
    }

    pub fn step(&mut self, events: &[Event], dt: f32) {
        self.cx.clock += dt;
        let pointer = (self.cx.desk.still < 6.0 && !self.cx.offline).then_some(self.cx.desk.pointer);
        self.cx.street.tick(dt, pointer);
        let mut go = Go::Stay;
        // Input during a change would act on a screen the player cannot see yet.
        let open = !self.covered();
        for e in events {
            let nav = self.menus.translate(e);
            // A controller may be connected but resting on the desk. Only
            // actual actions change the prompts, never its initial reports.
            if nav.is_some() {
                self.cx.controller = match e.source {
                    djc_input::Source::Pad(slot) => Some(slot),
                    djc_input::Source::Keyboard => None,
                };
            } else if let djc_input::Source::Pad(slot) = e.source
                && e.kind == Kind::Connected(false)
                && self.cx.controller == Some(slot)
            {
                self.cx.controller = None;
            }
            if let Kind::Fader { zone, .. } = e.kind {
                self.cx.fader = zone;
                self.cx.faders[device(e.source)] = zone;
            }
            if !open || !matches!(go, Go::Stay) {
                continue;
            }
            let Some(top) = self.stack.last_mut() else { return };
            // Asked first: the event itself may open a menu, which must not also receive it.
            let raw = top.raw();
            go = top.input(&mut self.cx, e);
            if let (Go::Stay, Some(nav), false) = (&go, nav, raw) {
                go = top.nav(&mut self.cx, nav);
            }
        }
        let repeat = self.menus.repeat(dt);
        if let Some(top) = self.stack.last_mut() {
            if let (Go::Stay, Some(nav), false, true) = (&go, repeat, top.raw(), open) {
                go = top.nav(&mut self.cx, nav);
            }
            let next = top.update(&mut self.cx, dt);
            if matches!(go, Go::Stay) {
                go = next;
            }
        }
        self.shift.t += if std::mem::take(&mut self.fresh) { 0.0 } else { dt };
        self.apply(go);
        let hands = self.stack.last().filter(|_| !self.covered()).map_or(Hands::Menu, |top| top.hands(&self.cx));
        if hands != self.hands {
            self.hands = hands;
            self.cx.input.set_hands(hands);
        }
        let quiet = !self.focused || !self.cx.settings.menu_music || self.quit || self.stack.iter().any(|s| s.quiet());
        let Cx { tune, audio, street, settings, .. } = &mut self.cx;
        tune.follow(audio, street, settings, quiet, dt);
    }

    /// Puts a screen on top without a transition, for captures.
    pub fn show(&mut self, screen: Box<dyn Screen>) {
        self.stack.push(screen);
        self.shift.t = length(self.shift.style);
    }

    fn covered(&self) -> bool {
        self.shift.t < COVERED * length(self.shift.style)
    }

    /// The running change of screens, with `t` from 0 to 1.
    pub fn shift(&self) -> Option<Shift> {
        let whole = length(self.shift.style);
        (self.shift.t < whole).then(|| Shift { t: self.shift.t / whole, ..self.shift })
    }

    fn apply(&mut self, go: Go) {
        if matches!(go, Go::Stay) {
            return;
        }
        let back = matches!(go, Go::Pop);
        let song = |s: Option<&Box<dyn Screen>>| s.is_some_and(|s| s.song());
        let style = match &go {
            Go::Push(s) if s.song() => Style::Spin,
            Go::Pop | Go::Replace(_) if song(self.stack.last()) => Style::Sort,
            _ => {
                let style = self.between.next();
                // Going back, the poster is torn off instead of rolled over.
                if back && style == Style::Roll { Style::Tear } else { style }
            }
        };
        let style = self.only.unwrap_or(style);
        match go {
            Go::Stay => {}
            Go::Push(s) => self.stack.push(s),
            Go::Replace(s) => {
                self.stack.pop();
                self.stack.push(s);
            }
            Go::Pop => {
                self.stack.pop();
                match self.stack.last_mut() {
                    Some(s) => s.resume(&mut self.cx),
                    None => self.quit = true,
                }
            }
            Go::Quit => self.quit = true,
        }
        self.cx.desk.reset();
        self.shift = Shift { number: self.shift.number.wrapping_add(1), t: 0.0, style, back };
        if !self.quit {
            // Vary the pitch.
            let rate = 0.94 + 0.12 * (self.shift.number as f32 * 0.618).fract();
            let sfx = &self.cx.sfx;
            let sound = match style {
                Style::Sort => None,
                Style::Crate => Some(&sfx.crates),
                Style::Ripple => Some(&sfx.ripple),
                Style::Flare => Some(&sfx.flare),
                Style::Glass => Some(&sfx.glass),
                Style::Ridges => Some(&sfx.ridges),
                Style::Roll => Some(&sfx.swipe),
                Style::Tear => Some(&sfx.tear),
                Style::Spin => Some(&sfx.scratch),
            };
            if let Some(clip) = sound {
                self.cx.audio.sfx(clip, 1.0, 0.0, rate);
            }
        }
        self.fresh = true;
    }

    /// Returns whether the window may close.
    pub fn close(&mut self) -> bool {
        self.stack.last_mut().is_none_or(|top| top.close(&mut self.cx))
    }

    /// Whether the pointer shows: always on desktop screens, elsewhere only just after it moved.
    pub fn show_pointer(&self) -> bool {
        !self.holds_mouse() && self.cx.desk.still < 1.5 || self.stack.last().is_some_and(|top| top.desktop())
    }

    /// Whether the mouse is a platter now, and no pointer.
    pub fn holds_mouse(&self) -> bool {
        self.focused && self.hands == Hands::KeysAndMouse
    }

    /// Whether somebody plays. Bumping the mouse does not take the song away from a turntable then.
    pub fn playing(&self) -> bool {
        matches!(self.hands, Hands::Keys | Hands::KeysAndMouse)
    }

    /// Turns a position in window pixels into layout units.
    pub fn locate(pixels: (u32, u32), x: f64, y: f64) -> Vec2 {
        let size = Self::layout(pixels);
        vec2(
            x as f32 / pixels.0.max(1) as f32 * size.x - (size.x - 1920.0) / 2.0,
            y as f32 / pixels.1.max(1) as f32 * size.y - (size.y - 1200.0) / 2.0,
        )
    }

    fn layout(pixels: (u32, u32)) -> Vec2 {
        let aspect = pixels.0.max(1) as f32 / pixels.1.max(1) as f32;
        vec2(1920.0 * (aspect / (16.0 / 9.0)).max(1.0), 1200.0 * (1.6 / aspect).max(1.0))
    }

    pub fn focus(&mut self, focused: bool) {
        self.cx.input.set_focused(focused);
        self.focused = focused;
        if !focused {
            self.cx.desk.lost();
            self.menus = Menus::default();
            if let Some(top) = self.stack.last_mut() {
                top.suspend(&mut self.cx);
            }
        }
    }

    /// Draws the top screen. The layout is 1920 by 1200 units, stretched to fill 16:10 to 16:9. Other shapes get
    /// extra room at the edges.
    pub fn draw(&mut self, c: &mut Canvas, pixels: (u32, u32)) {
        let size = Self::layout(pixels);
        c.reset(size);
        self.cx.stretch = (pixels.0 as f32 / size.x) / (pixels.1.max(1) as f32 / size.y);
        c.scope(|c| {
            c.translate((size.x - 1920.0) / 2.0, (size.y - 1200.0) / 2.0);
            if let Some(top) = self.stack.last_mut() {
                top.draw(&mut self.cx, c);
            }
        });
        if self.cx.settings.show_fps {
            let text = format!("{:.0} fps", 1.0 / self.cx.frame_time.max(1e-4));
            c.text(&mut self.cx.fonts, Face::Regular, &text, vec2(24.0, 36.0), 22.0, Align::Left, rgb(0xc8b430));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_input::Source;

    fn event(kind: Kind) -> Event {
        Event { time: 0.0, source: Source::Keyboard, kind }
    }

    #[test]
    fn the_pointer_lands_on_what_is_drawn_there() {
        for pixels in [(1920, 1200), (2560, 1440), (3440, 1440), (1000, 1000)] {
            let (w, h) = (pixels.0 as f64, pixels.1 as f64);
            let middle = App::locate(pixels, w / 2.0, h / 2.0);
            assert!(middle.distance(vec2(960.0, 600.0)) < 0.01, "{pixels:?}: {middle}");
            // The outermost layout units are always on screen.
            let (a, b) = (App::locate(pixels, 0.0, 0.0), App::locate(pixels, w, h));
            assert!(a.x <= 0.01 && a.y <= 0.01 && b.x >= 1919.99 && b.y >= 1199.99, "{pixels:?}: {a} to {b}");
        }
    }

    #[test]
    fn platter_steps_and_arrows_repeat() {
        let mut m = Menus::default();
        // One second at the same speed, reported at different rates. Rounding may cost one step.
        for reports in [40, 100, 1000] {
            let dt = 1.0 / reports as f32;
            let steps = (0..reports).filter_map(|_| m.translate(&event(Kind::Platter { raw: 4, dt }))).count();
            assert!((19..=20).contains(&steps), "{steps} steps from {reports} reports");
            m = Menus::default();
        }
        assert_eq!(m.translate(&event(Kind::Button { button: Button::Down, down: true })), Some(Nav::Down));
        assert_eq!(m.repeat(0.1), None);
        assert_eq!(m.repeat(0.3), Some(Nav::Down));
        m.translate(&event(Kind::Button { button: Button::Down, down: false }));
        assert_eq!(m.repeat(5.0), None);
    }

    #[test]
    fn transitions_are_shuffled_without_repeats() {
        let mut between = Shuffle::default();
        let seen: Vec<Style> = (0..600).map(|_| between.next()).collect();
        assert!(seen.windows(2).all(|w| w[0] != w[1]));
        for round in seen.chunks(MENUS.len()) {
            assert!(MENUS.iter().all(|s| round.contains(s)), "{round:?}");
        }
        assert_ne!(seen[..60], seen[60..120], "the order changes");
    }

    /// Title to a running song, pause, options and back out, with the audio engine on its silent backend, in real
    /// time.
    #[test]
    fn a_whole_visit() {
        let root = std::env::temp_dir().join(format!("djclone-visit-{}", std::process::id()));
        crate::capture::sampler_song(&root.join("songs")).unwrap();
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let mut app = App::new(Cx::new(&root, true).unwrap(), Box::new(crate::screens::Title::default()));
        let mut canvas = Canvas::new(djc_ui::vec2(1920.0, 1200.0));
        let mut run = |app: &mut App, press: Option<Button>, seconds: f32| {
            let mut events: Vec<Event> = press
                .iter()
                .flat_map(|&button| {
                    [true, false].map(|down| Event {
                        time: host_time(),
                        source: Source::Keyboard,
                        kind: Kind::Button { button, down },
                    })
                })
                .collect();
            for _ in 0..(seconds / 0.01) as u32 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                app.cx.audio.update();
                app.step(&events, 0.0105);
                app.draw(&mut canvas, (1920, 1200));
                events.clear();
            }
        };
        run(&mut app, None, 0.3);
        run(&mut app, Some(Button::Confirm), 1.2);
        let menu = app.stack.len();
        run(&mut app, Some(Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), menu + 1, "song select opens");
        assert_eq!(app.shift.number, 2, "one change for the menu and one for song select");
        run(&mut app, Some(Button::Blue), 1.2);
        assert_eq!(app.stack.len(), menu + 2, "the song opens");
        let at = |app: &App| app.cx.audio.clock().at(host_time());
        // Loading time varies, so poll.
        let limit = host_time() + 10.0;
        while !(app.cx.audio.clock().running() && at(&app) > 0.0) && host_time() < limit {
            run(&mut app, None, 0.1);
        }
        assert!(app.cx.audio.clock().running() && at(&app) > 0.0, "the song plays, at {}", at(&app));
        run(&mut app, Some(Button::Start), 0.3);
        let held = at(&app);
        run(&mut app, None, 0.3);
        assert!((at(&app) - held).abs() < 0.001, "pause holds the song");
        run(&mut app, Some(Button::Down), 0.1);
        run(&mut app, Some(Button::Down), 0.1);
        run(&mut app, Some(Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), menu + 3, "options open over the song");
        run(&mut app, Some(Button::Back), 1.2);
        assert!((at(&app) - held).abs() < 0.001, "options leave the song where it was");
        run(&mut app, Some(Button::Back), 2.6);
        assert!(at(&app) > held + 0.3, "the song goes on");
        run(&mut app, Some(Button::Start), 0.3);
        run(&mut app, Some(Button::Up), 0.1);
        run(&mut app, Some(Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), menu + 1, "quit returns to song select");
        _ = std::fs::remove_dir_all(root);
    }

    /// The mouse is a pointer in menus and a platter in songs, unless there is a real one.
    #[test]
    fn the_mouse_changes_hands() {
        let root = std::env::temp_dir().join(format!("djclone-hands-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let (hard, mode) = (djc_core::Difficulty::Hard, crate::screens::Mode::Player);
        let play = crate::screens::Play::new(&mut cx, &song, hard, mode).unwrap();
        let mut app = App::new(cx, Box::new(crate::screens::MainMenu::new()));
        app.show(Box::new(play));
        let run = |app: &mut App, events: &[Event]| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.cx.audio.update();
            app.step(events, 0.005);
        };
        run(&mut app, &[]);
        assert_eq!((app.hands, app.playing()), (Hands::Menu, false), "while it loads");
        let limit = host_time() + 20.0;
        while !app.playing() && host_time() < limit {
            run(&mut app, &[]);
        }
        assert!(app.hands == Hands::KeysAndMouse && app.holds_mouse());
        app.cx.controller = Some(0);
        run(&mut app, &[]);
        assert!(app.hands == Hands::Keys && !app.holds_mouse());
        let kind = Kind::Button { button: Button::Start, down: true };
        run(&mut app, &[Event { time: host_time(), source: Source::Keyboard, kind }]);
        assert_eq!(app.hands, Hands::Menu, "paused");
        _ = std::fs::remove_dir_all(root);
    }

    /// A second device joins on the battle screen, both play, and the results lead back.
    #[test]
    fn two_players() {
        use crate::screens::{Control, Setup};
        let root = std::env::temp_dir().join(format!("djclone-two-{}", std::process::id()));
        crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut app = App::new(Cx::new(&root, true).unwrap(), Box::new(crate::screens::MainMenu::new()));
        let mut canvas = Canvas::new(vec2(1920.0, 1200.0));
        let press = |source, button| {
            [true, false].map(|down| Event { time: host_time(), source, kind: Kind::Button { button, down } }).to_vec()
        };
        let mut run = |app: &mut App, mut events: Vec<Event>, seconds: f32| {
            for _ in 0..(seconds / 0.01) as u32 {
                std::thread::sleep(std::time::Duration::from_millis(3));
                app.cx.audio.update();
                app.step(&events, 0.01);
                app.draw(&mut canvas, (1920, 1200));
                events.clear();
            }
        };
        let (keys, deck) = (Source::Keyboard, Source::Pad(1));
        run(&mut app, vec![], 0.5);
        run(&mut app, press(keys, Button::Down), 0.1);
        run(&mut app, press(keys, Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), 2, "without a disc there is no campaign, so Battle comes second");
        // The other device joins with green, which does not start anything, and only changes its own difficulty.
        run(&mut app, press(deck, Button::Green), 0.1);
        assert_eq!(app.stack.len(), 2);
        let before = app.cx.settings.difficulty;
        run(&mut app, press(deck, Button::Right), 0.1);
        assert_eq!(app.cx.settings.difficulty, before);
        run(&mut app, press(deck, Button::Red), 0.1);
        assert_eq!(app.stack.len(), 2, "red leaves the battle, not the screen");
        run(&mut app, press(deck, Button::Green), 0.1);
        run(&mut app, press(keys, Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), 3, "song select");
        run(&mut app, press(deck, Button::Blue), 0.1);
        assert_eq!(app.stack.len(), 3, "no demo of a battle");
        run(&mut app, press(keys, Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), 4, "the battle opens");
        let limit = host_time() + 10.0;
        while !app.cx.audio.clock().running() && host_time() < limit {
            run(&mut app, vec![], 0.1);
        }
        assert!(app.cx.audio.clock().running());
        run(&mut app, press(deck, Button::Start), 0.3);
        assert!(!app.stack.last().unwrap().raw(), "either of them can pause");
        run(&mut app, press(keys, Button::Up), 0.1);
        run(&mut app, press(keys, Button::Confirm), 1.2);
        assert_eq!(app.stack.len(), 3, "quit returns to song select");

        // To the end without waiting for the music.
        let song = app.cx.library.songs[0].clone();
        let player = |name: &str, control| crate::screens::Player {
            name: name.into(),
            difficulty: djc_core::Difficulty::Hard,
            control,
            power: None,
        };
        let players = [player("A", Control::Device(keys)), player("B", Control::Cpu(0.5))];
        let setup = Setup { mode: djc_core::battle::Mode::Stars, players };
        let mut duel = crate::screens::Duel::new(&mut app.cx, &song, setup).unwrap();
        duel.show_end(&mut app.cx, 3.3);
        app.apply(Go::Push(Box::new(duel)));
        run(&mut app, vec![], 1.5);
        let finished = std::mem::take(&mut app.cx.finished);
        assert_eq!(
            finished,
            [Finished { song: song.id, difficulty: djc_core::Difficulty::Hard, stars: 0, won: Some(false) }]
        );
        assert_eq!(app.stack.len(), 4, "the results took its place");
        run(&mut app, press(keys, Button::Confirm), 0.1);
        run(&mut app, press(keys, Button::Confirm), 0.5);
        assert_eq!(app.stack.len(), 3);
        _ = std::fs::remove_dir_all(root);
    }

    /// Mouse and typing only: a new song from a file, renamed, saved, undone, played and left.
    #[test]
    fn making_a_song_with_the_mouse() {
        use djc_ui::{Key, Mods, MouseButton, Press};
        let root = std::env::temp_dir().join(format!("djclone-edit-{}", std::process::id()));
        crate::capture::sampler_song(&root.join("songs")).unwrap();
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let recording = root.join("songs/sampler/backing.wav");
        let mut app = App::new(Cx::new(&root, true).unwrap(), Box::new(crate::screens::MainMenu::new()));
        let mut canvas = Canvas::new(vec2(1920.0, 1200.0));
        let mut run = |app: &mut App, seconds: f32| {
            for _ in 0..(seconds / 0.01) as u32 {
                std::thread::sleep(std::time::Duration::from_millis(3));
                app.cx.audio.update();
                app.step(&[], 0.01);
                app.draw_live(&mut canvas, (1920, 1200), 0.01);
            }
        };
        let click = |app: &mut App, x: f32, y: f32| {
            app.cx.desk.moved(vec2(x, y));
            app.cx.desk.button(MouseButton::Left, true);
            app.cx.desk.button(MouseButton::Left, false);
        };
        let key = |app: &mut App, key: Key, mods: Mods| app.cx.desk.key(Press { key, mods, repeat: false });
        let saved = || -> String {
            let new = std::fs::read_dir(root.join("songs"))
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| !p.ends_with("sampler"))
                .expect("a new song folder");
            std::fs::read_to_string(new.join("project.json")).unwrap()
        };

        run(&mut app, 0.6);
        click(&mut app, 400.0, 555.0);
        run(&mut app, 1.0);
        assert_eq!(app.stack.len(), 2, "Edit opens the list");
        click(&mut app, 400.0, 340.0);
        run(&mut app, 1.0);
        assert_eq!(app.stack.len(), 3, "New... opens");
        // No file chosen yet.
        click(&mut app, 1670.0, 1078.0);
        run(&mut app, 0.1);
        assert_eq!(app.stack.len(), 3);
        app.cx.desk.drop_file(recording);
        let limit = host_time() + 20.0;
        while app.stack.len() == 3 && std::fs::read_dir(root.join("songs")).unwrap().count() == 1 && host_time() < limit
        {
            // Only works once the file has been analysed.
            click(&mut app, 1670.0, 1078.0);
            run(&mut app, 0.1);
        }
        run(&mut app, 1.0);
        assert!(app.stack.last().unwrap().desktop(), "the editor opens");
        assert!(saved().contains("\"backing\""), "named after the file");

        key(&mut app, Key::F(3), Mods::NONE);
        run(&mut app, 0.1);
        click(&mut app, 400.0, 230.0);
        run(&mut app, 0.02);
        app.cx.desk.typed("Mon Prémier Mix");
        run(&mut app, 0.02);
        key(&mut app, Key::Char('s'), Mods::CTRL);
        run(&mut app, 0.1);
        assert!(saved().contains("Mon Prémier Mix"));
        key(&mut app, Key::Char('z'), Mods::CTRL);
        run(&mut app, 0.1);
        assert!(!app.close(), "unsaved work keeps the window open");
        run(&mut app, 0.05);
        // Esc cancels the question.
        key(&mut app, Key::Escape, Mods::NONE);
        run(&mut app, 0.05);
        key(&mut app, Key::Char('y'), Mods::CTRL);
        run(&mut app, 0.05);
        assert!(app.close(), "redone, so there is nothing left to save");

        let limit = host_time() + 20.0;
        while !app.cx.audio.clock().running() && host_time() < limit {
            key(&mut app, Key::Space, Mods::NONE);
            run(&mut app, 0.3);
        }
        assert!(app.cx.audio.clock().running(), "Space plays");
        for f in 1..=4 {
            key(&mut app, Key::F(f), Mods::NONE);
            run(&mut app, 0.1);
        }
        key(&mut app, Key::Escape, Mods::NONE);
        run(&mut app, 1.0);
        assert_eq!(app.stack.len(), 2, "back at the list");
        _ = std::fs::remove_dir_all(root);
    }

    /// The Delete key asks first. Esc keeps the song and Enter removes it, however the two devices report them.
    #[test]
    fn deleting_a_song() {
        use djc_ui::{Key, Mods, Press};
        let root = std::env::temp_dir().join(format!("djclone-delete-{}", std::process::id()));
        crate::capture::sampler_song(&root.join("songs")).unwrap();
        let cx = Cx::new(&root, true).unwrap();
        assert_eq!(cx.library.songs.len(), 1);
        let list = crate::screens::EditList::new(&cx);
        let mut app = App::new(cx, Box::new(list));
        let mut canvas = Canvas::new(vec2(1920.0, 1200.0));
        let mut frames = |app: &mut App, button: Option<Button>, key: Option<Key>| {
            let mut events: Vec<Event> = button
                .iter()
                .flat_map(|&button| [true, false].map(|down| event(Kind::Button { button, down })))
                .collect();
            for i in 0..20 {
                // The window reports a key slightly later than the input thread.
                if let (1, Some(key)) = (i, key) {
                    app.cx.desk.key(Press { key, mods: Mods::NONE, repeat: false });
                }
                app.step(&events, 0.02);
                app.draw_live(&mut canvas, (1920, 1200), 0.02);
                events.clear();
            }
        };
        let there = || root.join("songs/sampler/song.json").exists();
        // "New..." cannot be deleted.
        frames(&mut app, None, Some(Key::Delete));
        frames(&mut app, Some(Button::Down), None);
        frames(&mut app, None, Some(Key::Delete));
        frames(&mut app, Some(Button::Back), Some(Key::Escape));
        assert_eq!(app.stack.len(), 1, "Esc answers the question and does not leave");
        assert!(there());
        frames(&mut app, None, Some(Key::Delete));
        frames(&mut app, Some(Button::Confirm), Some(Key::Enter));
        assert!(!there() && root.join("deleted/sampler/song.json").exists());
        assert!(app.cx.library.songs.is_empty(), "the Play list knows");
        assert_eq!(app.stack.len(), 1, "and nothing else has opened");
        _ = std::fs::remove_dir_all(root);
    }
}
