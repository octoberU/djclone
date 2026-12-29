//! Song editor: the project, a shared playhead and the four tabs.

mod art;
mod assist;
mod autoplay;
mod compose;
mod difficulties;
mod metadata;
mod mix;
mod place;
mod sound;
mod strip;
#[cfg(test)]
mod tests;
mod timeline;
mod toolbar;
mod tools;
mod transport;
mod view;

use crate::app::{Cx, Go, Loading, Screen, load_stems};
use crate::highway::Trial;
use crate::pads::Pads;
use crate::rub::Rub;
use crate::screens::work::SongWork;
use crate::widgets::{Look, button, choice, dialog};
use crate::{look, theme};
use autoplay::Autoplay;
use djc_analysis::Waveform;
use djc_core::{Chart, Difficulty, TempoMap};
use djc_edit::moves::Ear;
use djc_edit::{Document, Problem};
use djc_ui::{Align, Canvas, Color, Face, Key, Mods, Paint, Rect, rgb, rgba, vec2};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use transport::{SNAPS, Transport};

/// Bottom of the tab bar, and top of the playback bar.
const TOP: f32 = 70.0;
const BOTTOM: f32 = 1090.0;
/// Area of the tab.
const MAIN: Rect = Rect::new(0.0, TOP, 1920.0, BOTTOM - TOP);
const AUTOSAVE: f32 = 60.0;
/// Seconds without a change before a new undo step begins.
const PAUSE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Compose,
    Mix,
    Metadata,
    View,
}

const TABS: [(Tab, &str); 4] =
    [(Tab::Compose, "COMPOSE"), (Tab::Mix, "MIX"), (Tab::Metadata, "METADATA"), (Tab::View, "VIEW")];

/// What to do after the question about unsaved work.
#[derive(Clone, Copy, PartialEq)]
enum Leave {
    Back,
    Quit,
}

struct Waves {
    all: Waveform,
    stems: [Option<Waveform>; 4],
}

/// What the highway was built from.
struct Shown {
    chart: Arc<Chart>,
    tempo: TempoMap,
    difficulty: Difficulty,
    scored: bool,
    /// Can change without the tempo, by moving the end of the mix.
    length: f64,
}

struct Toast {
    text: String,
    color: Color,
    left: f32,
}

pub struct Editor {
    doc: Document,
    tab: Tab,
    difficulty: Difficulty,
    transport: Transport,
    /// `None` for songs without a mix, whose audio is only loaded.
    sound: Option<sound::Sound>,
    loading: Option<Loading>,
    waves: Option<Waves>,
    drawing_waves: Option<Receiver<Waves>>,
    auto: Option<(Shown, Autoplay)>,
    /// Scratch movement in View.
    rub: Rub,
    pads: Pads,
    /// Hit sounds in View. Compose has its own switch.
    view_hits: bool,
    problems: (u64, Vec<Problem>),
    mix: mix::MixTab,
    compose: compose::Compose,
    assist: Option<assist::Assist>,
    /// What both songs do, once assisted mapping has listened to them.
    ear: Option<(assist::Basis, Arc<Ear>)>,
    /// Notes on the highway that are only tried out.
    trial: Option<Trial>,
    /// The difficulty list is open.
    picking: bool,
    toast: Option<Toast>,
    asking: Option<Leave>,
    export: Exporting,
    go: Go,
    /// Seconds since the last change and the last automatic save.
    quiet: f32,
    revision: u64,
    autosaved: f32,
    /// Continue playing after the playhead is released.
    resume: bool,
}

impl Editor {
    pub fn new(cx: &mut Cx, doc: Document) -> Self {
        Self::with_work(cx, doc, vec![])
    }

    /// Takes over jobs that were already started for the songs.
    pub fn with_work(cx: &mut Cx, doc: Document, work: Vec<SongWork>) -> Self {
        cx.audio.stop(0.2);
        cx.audio.effect(None);
        (0..3).for_each(|stem| cx.audio.scratch(stem, None));
        let p = doc.project();
        let place = place::Place::of(cx, doc.id(), p);
        let sound = sound::Sound::new(&doc, work);
        let loading = (sound.is_none() && doc.stem_paths().iter().any(Option::is_some)).then(|| {
            load_stems(doc.stem_paths().map(|p| p.map(djc_song::Source::Disk)), p.song.gain, cx.audio.sample_rate())
        });
        let mut transport = Transport::new(p.song.tempo.clone(), p.song.length);
        transport.seek(cx, place.at);
        let toast = doc.recovered().then(|| Toast {
            text: "Brought back work that was not saved. Undo to drop it.".into(),
            color: look::ACID,
            left: 8.0,
        });
        Self {
            tab: Tab::Compose,
            difficulty: place.difficulty,
            transport,
            sound,
            loading,
            waves: None,
            drawing_waves: None,
            auto: None,
            rub: Rub::default(),
            pads: Pads::default(),
            view_hits: true,
            problems: (u64::MAX, vec![]),
            mix: Default::default(),
            compose: Default::default(),
            assist: None,
            ear: None,
            trial: None,
            picking: false,
            toast,
            asking: None,
            export: Exporting::No,
            go: Go::Stay,
            quiet: 0.0,
            revision: doc.revision(),
            autosaved: 0.0,
            resume: false,
            doc,
        }
    }

    /// For captures.
    pub fn at(mut self, cx: &mut Cx, tab: Tab, seconds: f64) -> Self {
        self.tab = tab;
        self.transport.seek(cx, seconds);
        self
    }

    fn tell(&mut self, text: impl Into<String>, color: Color) {
        self.toast = Some(Toast { text: text.into(), color, left: 4.0 });
    }

    fn tempo(&self) -> TempoMap {
        self.doc.project().song.tempo.clone()
    }

    fn leave(&mut self, cx: &mut Cx, how: Leave) {
        if let Exporting::Packing(_, then) = &mut self.export {
            // Once the zip is complete.
            *then = Some(how);
            return;
        }
        self.transport.pause(cx);
        self.rub.follow(&mut cx.audio, None);
        self.pads.follow(&mut cx.audio, None, 0.0, |t| t);
        self.remember_place(cx);
        self.go = match how {
            Leave::Back => Go::Pop,
            Leave::Quit => Go::Quit,
        };
    }

    fn undo(&mut self, cx: &mut Cx, back: bool) {
        cx.desk.set_focus(None);
        let before = self.assist.is_some().then(|| self.doc.project().clone());
        let what = if back { self.doc.undo() } else { self.doc.redo() };
        if let Some(what) = what {
            self.tell(format!("{}: {what}", if back { "Undone" } else { "Redone" }), look::DUST);
            if let Some(before) = before {
                self.follow_undo(cx, &before);
            }
        }
    }

    /// Rebuilds the highway if the chart, tempo or length changed.
    fn refresh(&mut self) {
        let p = self.doc.project();
        let scored = self.tab == Tab::View;
        if !p.charts.contains_key(&self.difficulty)
            && let Some(&d) = p.charts.keys().next_back()
        {
            self.difficulty = d;
        }
        // While mapping with help, what is tried out.
        let tried = self.assist.as_ref().and_then(|a| a.chart());
        let chart = p.charts.get(&self.difficulty).map(|s| tried.unwrap_or_else(|| s.chart.clone()));
        let fresh = |s: &Shown| {
            s.difficulty == self.difficulty
                && s.scored == scored
                && s.length == p.song.length
                && s.tempo == p.song.tempo
                && chart.as_ref().is_some_and(|c| Arc::ptr_eq(c, &s.chart))
        };
        if self.auto.as_ref().is_some_and(|(s, _)| fresh(s)) {
            return;
        }
        let Some(chart) = chart else {
            self.auto = None;
            return;
        };
        // View leaves out what the ends of the mix cut off, Compose shows it.
        let played = if scored { p.played(&chart) } else { chart.clone() };
        match played.compile(&p.song.tempo) {
            Ok(compiled) => {
                let tracks = p.song.tracks.iter().map(|t| (t.artist.clone(), t.title.clone())).collect();
                let mut auto = Autoplay::new(Arc::new(compiled), self.difficulty, tracks, p.song.length, scored);
                if let Some((_, old)) = self.auto.take().filter(|_| self.assist.is_some()) {
                    auto.take_over(old);
                }
                self.auto = Some((
                    Shown {
                        chart,
                        tempo: p.song.tempo.clone(),
                        difficulty: self.difficulty,
                        scored,
                        length: p.song.length,
                    },
                    auto,
                ));
            }
            Err(e) => {
                // Show nothing rather than an outdated chart.
                self.auto = None;
                self.tell(format!("This chart cannot be shown: {e}"), theme::RED);
            }
        }
    }

    fn load(&mut self, cx: &mut Cx) {
        if let Some(rx) = &self.loading {
            // Captures must not depend on how fast this computer is.
            match if cx.offline { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() } {
                Ok(Ok(music)) => {
                    let music = Arc::new(music);
                    let (tx, waves) = std::sync::mpsc::channel();
                    let m = music.clone();
                    std::thread::spawn(move || {
                        let clips: Vec<_> = m.stems.iter().flatten().map(|c| &**c).collect();
                        _ = tx.send(Waves {
                            all: Waveform::mix(&clips),
                            stems: m.stems.each_ref().map(|s| s.as_ref().map(|c| Waveform::new(c))),
                        });
                    });
                    self.drawing_waves = Some(waves);
                    self.transport.music = Some(music);
                    self.loading = None;
                }
                Ok(Err(e)) => {
                    self.tell(format!("The sound could not be loaded: {e:#}"), theme::RED);
                    self.loading = None;
                }
                Err(_) => {}
            }
        }
        if let Some(w) =
            self.drawing_waves.as_ref().and_then(|rx| if cx.offline { rx.recv().ok() } else { rx.try_recv().ok() })
        {
            self.waves = Some(w);
            self.drawing_waves = None;
        }
    }

    fn draw_top(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::shelf(c, 0.0, TOP, true);
        let on = TABS.iter().position(|t| t.0 == self.tab);
        if let Some(i) = choice(c, cx, "tab", Rect::new(30.0, 11.0, 720.0, 48.0), &TABS.map(|t| t.1), on) {
            self.tab = TABS[i].0;
            cx.desk.set_focus(None);
        }
        let title = self.doc.project().song.title();
        let title = if title.is_empty() { "Untitled".into() } else { title };
        let mut x = 790.0;
        if self.has_difficulty() {
            self.draw_difficulty(cx, c);
            x = difficulties::BUTTON.right() + 24.0;
        }
        let title = cx.fonts.fit(Face::Bold, &title, 28.0, 1290.0 - x);
        let w = theme::label(c, &mut cx.fonts, &title, vec2(x, 45.0), 28.0, Align::Left, look::CREAM);
        if self.doc.dirty() {
            c.circle(vec2(x + w + 20.0, 36.0), 6.0, look::ACID);
        }
        let (undo, redo) = (self.doc.can_undo().is_some(), self.doc.can_redo().is_some());
        let look = |yes: bool| if yes { Look::Plain } else { Look::Off };
        if button(c, cx, "undo", Rect::new(1330.0, 11.0, 110.0, 48.0), "UNDO", look(undo)) {
            self.undo(cx, true);
        }
        if button(c, cx, "redo", Rect::new(1448.0, 11.0, 110.0, 48.0), "REDO", look(redo)) {
            self.undo(cx, false);
        }
        if button(
            c,
            cx,
            "save",
            Rect::new(1566.0, 11.0, 150.0, 48.0),
            "SAVE",
            if self.doc.dirty() { Look::Main } else { Look::Plain },
        ) {
            self.save(cx, None);
        }
        let busy = !matches!(self.export, Exporting::No);
        if button(
            c,
            cx,
            "export",
            Rect::new(1724.0, 11.0, 166.0, 48.0),
            if busy { "EXPORTING" } else { "EXPORT" },
            if busy { Look::Off } else { Look::Plain },
        ) {
            self.export = Exporting::Saving;
            self.save(cx, None);
        }
    }

    fn draw_toast(&self, cx: &mut Cx, c: &mut Canvas) {
        let Some(t) = &self.toast else { return };
        let text = cx.fonts.fit(Face::Regular, &t.text, 26.0, 1500.0);
        let w = cx.fonts.width(Face::Regular, &text, 26.0) + 48.0;
        // Stay above the note strip in Compose.
        let floor = if self.tab == Tab::Compose { strip::AREA.y } else { BOTTOM };
        let r = Rect::new(960.0 - w / 2.0, floor - 70.0, w, 50.0);
        c.scope(|c| {
            c.fade((t.left * 4.0).min(1.0));
            c.rect(r, 4.0, Paint::from(rgb(0x120d14)).stroke(2.0, t.color).shadow(0.0, 6.0, 18.0, rgba(0, 0.8)));
            c.text(&mut cx.fonts, Face::Regular, &text, vec2(960.0, r.y + 34.0), 26.0, Align::Center, look::CREAM);
        });
    }

    fn shortcuts(&mut self, cx: &mut Cx) {
        let tempo = self.tempo();
        let d = &mut cx.desk;
        if d.take(Key::Char('s'), Mods::CTRL) {
            self.save(cx, None);
            return;
        }
        let undo = d.take_repeating(Key::Char('z'), Mods::CTRL);
        let redo = d.take_repeating(Key::Char('y'), Mods::CTRL) + d.take_repeating(Key::Char('z'), Mods::CTRL_SHIFT);
        (0..undo).for_each(|_| self.undo(cx, true));
        (0..redo).for_each(|_| self.undo(cx, false));
        for (i, (tab, _)) in TABS.iter().enumerate() {
            if cx.desk.take(Key::F(i as u8 + 1), Mods::NONE) {
                self.tab = *tab;
                cx.desk.set_focus(None);
            }
        }
        if cx.desk.take(Key::Space, Mods::NONE) {
            self.transport.toggle(cx);
        }
        let bar = SNAPS[self.transport.snap].0 * 4;
        for (key, steps) in [(Key::Left, -1), (Key::Right, 1), (Key::PageUp, -bar), (Key::PageDown, bar)] {
            let times = cx.desk.take_repeating(key, Mods::NONE) as i32;
            if times > 0 {
                self.transport.step(cx, &tempo, steps * times);
            }
        }
        if cx.desk.take(Key::Home, Mods::NONE) {
            self.transport.seek(cx, 0.0);
        }
        if cx.desk.take(Key::End, Mods::NONE) {
            self.transport.seek(cx, self.transport.length);
        }
        // Wheel up goes back in time, as in other rhythm game editors.
        let fast = cx.desk.mods.shift;
        let snapping = cx.desk.mods.ctrl;
        let notches = cx.desk.wheel_over(MAIN.grow(2000.0)).round() as i32;
        if notches != 0 {
            if snapping {
                self.transport.snap = (self.transport.snap as i32 + notches).clamp(0, SNAPS.len() as i32 - 1) as usize;
            } else {
                self.transport.step(cx, &tempo, -notches * if fast { bar } else { 1 });
            }
        }
        if cx.desk.take(Key::Escape, Mods::NONE) {
            if self.doc.dirty() {
                self.transport.pause(cx);
                self.asking = Some(Leave::Back);
            } else {
                self.leave(cx, Leave::Back);
            }
        }
    }

    fn ask(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(how) = self.asking else { return };
        match dialog(c, cx, "Save changes?", "", &["SAVE", "DON'T SAVE", "CANCEL"]) {
            Some(0) => {
                self.asking = None;
                self.save(cx, Some(how));
            }
            Some(1) => {
                self.asking = None;
                if let Err(e) = self.doc.abandon() {
                    log::warn!("could not remove the automatic save: {e}");
                }
                self.leave(cx, how);
            }
            Some(_) => self.asking = None,
            None => {}
        }
    }
}

enum Exporting {
    No,
    /// Save first, so the zip has the current state.
    Saving,
    Packing(djc_mix::Export, Option<Leave>),
}

impl Screen for Editor {
    fn quiet(&self) -> bool {
        true
    }

    fn raw(&self) -> bool {
        true
    }
    fn desktop(&self) -> bool {
        true
    }

    fn close(&mut self, cx: &mut Cx) -> bool {
        if self.quit_after_writing() {
            return false;
        }
        if !self.doc.dirty() {
            if matches!(self.export, Exporting::Packing(..)) {
                self.leave(cx, Leave::Quit);
                return false;
            }
            self.remember_place(cx);
            return true;
        }
        self.transport.pause(cx);
        self.asking = Some(Leave::Quit);
        false
    }

    fn suspend(&mut self, cx: &mut Cx) {
        self.transport.pause(cx);
        self.mix.pause(cx);
        // The window may be closed from here.
        self.remember_place(cx);
        if let Err(e) = self.doc.autosave() {
            log::warn!("automatic save failed: {e}");
        }
        // The button may be released in another window.
        self.compose.cancel();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.load(cx);
        self.update_assist(cx, dt);
        self.update_sound(cx, dt);
        self.update_export(cx);
        self.update_timing(cx);
        self.transport.update(cx);
        self.land(cx);
        self.refresh();
        if let Some((_, auto)) = &mut self.auto {
            if let Some(music) = &self.transport.music {
                auto.highway_mut().mix_cues(music, !cx.offline);
            }
            auto.highway_mut().trial = self.trial.filter(|_| self.assist.is_some());
            auto.face(cx.settings.lane_speed, cx.settings.input.flipped);
            let events = auto.go(self.transport.at(), dt, self.transport.playing());
            // Only View plays the game sounds.
            if self.tab == Tab::View {
                events.iter().for_each(|e| cx.play_event(e));
            }
            let mut gains = auto.gains();
            if self.sound.is_none() {
                gains.iter_mut().zip(self.mix.finished_gains()).for_each(|(g, k)| *g *= k);
            }
            self.transport.gains(cx, gains);
            if self.transport.playing() {
                auto.follow_dial(cx);
            }
        }
        let played = self.auto.as_ref().filter(|_| self.transport.playing()).map(|(_, auto)| auto);
        let scratched = played.filter(|_| self.tab == Tab::View || self.assist.is_some());
        self.rub.follow(&mut cx.audio, scratched.map(|auto| auto.session()));
        // The next lap of a loop is shown after it, but plays where the loop begins.
        let around = self.transport.around().filter(|a| a.0 < a.1);
        let place = |t: f64| around.filter(|a| t >= a.1 - 1e-6).map_or(t, |(from, to)| t - to + from);
        match played {
            Some(auto) => self.pads.play(&mut cx.audio, auto.chart(), self.transport.at(), place),
            None => self.pads.follow(&mut cx.audio, None, 0.0, place),
        }
        self.play_hits(cx);
        if let Some(t) = &mut self.toast {
            t.left -= dt;
            if t.left <= 0.0 {
                self.toast = None;
            }
        }
        self.quiet += dt;
        if self.revision != self.doc.revision() {
            (self.revision, self.quiet) = (self.doc.revision(), 0.0);
        } else if self.quiet > PAUSE {
            self.doc.settle();
        }
        if self.problems.0 != self.revision && self.quiet > 0.1 || self.problems.0 == u64::MAX {
            self.problems = (self.revision, self.doc.project().problems());
        }
        self.autosaved += dt;
        // With help, the song hardly ever stops.
        if self.autosaved > AUTOSAVE && (!self.transport.playing() || self.assist.is_some()) {
            self.autosaved = 0.0;
            if let Err(e) = self.doc.autosave() {
                self.tell(format!("Automatic save failed: {e}"), theme::RED);
            }
        }
        std::mem::replace(&mut self.go, Go::Stay)
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        cx.desk.blocked = self.asking.is_some() || self.picking || self.writing() || self.mix.busy();
        match self.tab {
            Tab::Compose => self.draw_compose(cx, c),
            Tab::Mix => self.draw_mix(cx, c),
            Tab::Metadata => self.draw_metadata(cx, c),
            Tab::View => self.draw_view(cx, c),
        }
        let k = if self.tab == Tab::View { self.controls_visible(cx) } else { 1.0 };
        if k > 0.0 {
            c.scope(|c| {
                c.fade(k);
                self.draw_top(cx, c);
                self.draw_timeline(cx, c);
                if self.tab == Tab::View {
                    self.draw_view_controls(cx, c);
                }
            });
        }
        self.shortcuts(cx);
        self.draw_toast(cx, c);
        cx.desk.blocked = self.asking.is_some() || self.writing();
        self.draw_timing_window(cx, c);
        cx.desk.blocked = self.asking.is_some() || self.writing();
        self.draw_difficulty_list(cx, c);
        cx.desk.blocked = false;
        self.ask(cx, c);
        self.draw_writing(cx, c);
    }
}
