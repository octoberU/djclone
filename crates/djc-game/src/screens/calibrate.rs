//! Finds the two delays: the player presses along to a click, then to notes that make no sound.
//!
//! Both are how late the presses are. In play, the first one moves judging and picture, the second one the picture on
//! top of that. So someone who plays by ear and someone who plays by eye both hit, each with their own habits included.

mod falling;

use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::settings::Settings;
use crate::sfx::Sfx;
use crate::street::Spot;
use crate::theme;
use djc_audio::Music;
use djc_input::{Button, Event, Kind};
use djc_platform::host_time;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, rgb, rgba, vec2};
use falling::Falling;
use std::sync::Arc;

const BPM: f64 = 100.0;
const BEATS: usize = 64;
/// Clicks at the start that do not count.
const WARMUP: usize = 4;
const CLICKS: usize = 16;
const NOTES: usize = 10;

pub struct Calibrate {
    /// The second step, once it has begun.
    falling: Option<Falling>,
    started: bool,
    /// How late each press was, in ms.
    taps: Vec<f32>,
    result: Option<Outcome>,
    flash: Timeline,
    /// Since the step began.
    shown: Timeline,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Offset(f32),
    Unsteady,
}

/// Mean tap error without outliers.
fn judge(taps: &[f32]) -> Outcome {
    let mut v = taps.to_vec();
    v.sort_by(f32::total_cmp);
    let median = v[v.len() / 2];
    let mut spread: Vec<f32> = v.iter().map(|t| (t - median).abs()).collect();
    spread.sort_by(f32::total_cmp);
    if spread[spread.len() / 2] > 35.0 {
        return Outcome::Unsteady;
    }
    let near: Vec<f32> = v.into_iter().filter(|t| (t - median).abs() < 60.0).collect();
    Outcome::Offset((near.iter().sum::<f32>() / near.len() as f32).round())
}

impl Calibrate {
    pub fn new() -> Self {
        Self {
            falling: None,
            started: false,
            taps: vec![],
            result: None,
            flash: Timeline { t: 9.0 },
            shown: Timeline::default(),
        }
    }

    /// For captures: the second step after `time` seconds and some presses.
    pub fn posed(settings: &Settings, time: f64, taps: &[f32]) -> Self {
        let mut s = Self { started: true, taps: taps.to_vec(), ..Self::new() };
        let start = host_time() - time;
        let mut falling = Falling::new(settings, start);
        for i in 0..(time * 60.0) as usize {
            let now = start + i as f64 / 60.0;
            falling.update(now, 0.0, 1.0 / 60.0);
            if falling.press(now - 0.2).is_some() {
                falling.release();
            }
        }
        s.falling = Some(falling);
        s.finish();
        s
    }

    fn start(&mut self, cx: &mut Cx) {
        if self.falling.is_some() {
            self.falling = Some(Falling::new(&cx.settings, host_time()));
        } else {
            let clip = Arc::new(Sfx::metronome(cx.audio.sample_rate(), BPM, BEATS));
            cx.audio.play(
                Arc::new(Music { stems: [None, None, None, Some(clip)], gain: 1.0, live: None, around: None }),
                -0.8,
                0.0,
            );
            cx.audio.stem_gains([1.0; 4]);
        }
        (self.started, self.result) = (true, None);
        self.taps.clear();
    }

    /// From the sound to the screen.
    fn go_on(&mut self, cx: &mut Cx) {
        cx.audio.stop(0.2);
        cx.play_sfx(|s| &s.confirm);
        self.falling = Some(Falling::new(&cx.settings, host_time()));
        self.shown.restart();
        self.start(cx);
    }

    /// Presses that do not count, and those that do.
    fn needed(&self) -> (usize, usize) {
        if self.falling.is_some() { (0, NOTES) } else { (WARMUP, CLICKS) }
    }

    fn finish(&mut self) -> bool {
        let (warmup, needed) = self.needed();
        let done = self.taps.len() == warmup + needed;
        if done {
            self.result = Some(judge(&self.taps[warmup..]));
        }
        done
    }
}

impl Screen for Calibrate {
    fn quiet(&self) -> bool {
        true
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        let Kind::Button { button: Button::Green | Button::Confirm, down } = e.kind else { return Go::Stay };
        if !down {
            self.falling.iter_mut().for_each(Falling::release);
        }
        if !down || self.result.is_some() || !self.started {
            return Go::Stay;
        }
        let late = match &mut self.falling {
            Some(f) => f.press(e.time),
            None if cx.audio.clock().running() => {
                let beat = cx.audio.clock().at(e.time) * BPM / 60.0;
                (beat >= -0.5).then(|| (beat - beat.round()) * 60.0 / BPM)
            }
            None => None,
        };
        if let Some(late) = late {
            self.flash.restart();
            self.taps.push(late as f32 * 1000.0);
            if self.finish() {
                cx.audio.stop(0.4);
            }
        }
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        // The last press must not also answer the question that follows it.
        let ready = self.flash.t > 0.5;
        match (nav, self.result) {
            (Nav::Back, _) => {
                cx.audio.stop(0.2);
                super::pop(cx)
            }
            (Nav::Confirm, Some(Outcome::Offset(ms))) if ready => {
                let screen = self.falling.is_some();
                let delay = if screen { &mut cx.settings.video_offset } else { &mut cx.settings.audio_offset };
                *delay = ms.clamp(-Settings::MOST_DELAY, Settings::MOST_DELAY);
                cx.save_settings();
                if screen {
                    return super::pop(cx);
                }
                self.go_on(cx);
                Go::Stay
            }
            (Nav::Alt, Some(_)) | (Nav::Confirm, Some(Outcome::Unsteady)) if ready => {
                self.start(cx);
                Go::Stay
            }
            (Nav::Alt, None) if self.falling.is_some() => super::pop(cx),
            (Nav::Alt, None) => {
                self.go_on(cx);
                Go::Stay
            }
            _ => Go::Stay,
        }
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.flash.tick(dt);
        self.shown.tick(dt);
        if !self.started {
            self.start(cx);
        }
        if self.result.is_some() {
            return Go::Stay;
        }
        // Again from the start if the player took a long break.
        let over = match &mut self.falling {
            Some(f) => {
                f.update(host_time(), cx.frame_time, dt);
                f.over()
            }
            None => cx.audio.clock().running() && cx.audio.clock().at(host_time()) > BEATS as f64 * 60.0 / BPM,
        };
        if over {
            self.start(cx);
        }
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        if self.falling.is_some() {
            self.draw_screen_step(cx, c)
        } else {
            self.draw_audio_step(cx, c)
        }
        let screen = self.falling.is_some();
        let hints: &[(&str, Color, &str)] = match self.result {
            Some(Outcome::Offset(_)) => &[
                (if screen { "SAVE" } else { "SAVE, THEN THE SCREEN" }, theme::GREEN, "Enter"),
                ("TRY AGAIN", theme::BLUE, look::BLUE_KEY),
                ("CANCEL", theme::RED, "Esc"),
            ],
            Some(Outcome::Unsteady) => &[("TRY AGAIN", theme::GREEN, "Enter"), ("CANCEL", theme::RED, "Esc")],
            None => {
                &[("TAP", theme::GREEN, "Enter"), ("SKIP", theme::BLUE, look::BLUE_KEY), ("CANCEL", theme::RED, "Esc")]
            }
        };
        c.scope(|c| {
            if screen && self.result.is_none() {
                // Off the record, whose buttons have to be seen.
                c.translate(-134.0, -590.0);
            }
            look::hints(cx, c, hints);
        });
    }
}

/// Without a sign for zero.
fn signed(ms: f32) -> String {
    if ms.round() == 0.0 { "0".into() } else { format!("{ms:+.0}") }
}

/// Centered lines.
fn say(c: &mut Canvas, cx: &mut Cx, y: f32, size: f32, color: Color, text: &str) {
    for (i, line) in cx.fonts.wrap(Face::Regular, text, size, 900.0).iter().enumerate() {
        let at = vec2(960.0, y + i as f32 * size * 1.25);
        c.text(&mut cx.fonts, Face::Regular, line, at, size, Align::Center, color);
    }
}

impl Calibrate {
    fn draw_audio_step(&self, cx: &mut Cx, c: &mut Canvas) {
        let (x, w) = (460.0, 1000.0);
        let shown = Timeline { t: 9.0 };
        look::board(cx, c, Spot::Settings, (x, w), "AUDIO DELAY", 0.05, &shown, |cx, c| {
            let words = "Press green on every click. Go by your ears only.";
            say(c, cx, 350.0, 32.0, theme::TEXT, words);
            self.boxes(c, 500.0);
            self.ruler(cx, c, Rect::new(x + 90.0, 640.0, w - 180.0, 6.0));
            if self.result.is_none() && self.taps.len() < WARMUP {
                say(c, cx, 830.0, 30.0, theme::MUTED, "The first four taps are practice.");
            }
            self.verdict(cx, c, 830.0, "click", cx.settings.audio_offset);
        });
    }

    fn draw_screen_step(&self, cx: &mut Cx, c: &mut Canvas) {
        if let Some(f) = &self.falling {
            f.draw(c, &mut cx.fonts, cx.settings.backdrop);
        }
        c.rect(c.bounds(), 0.0, rgba(0, 1.0 - self.shown.ease(0.0, 0.5, Ease::OutCubic)));
        let color = look::accent(Spot::Settings).0;
        if self.result.is_some() {
            c.rect(c.bounds(), 0.0, rgba(0, 0.6));
            let r = Rect::new(460.0, 330.0, 1000.0, 520.0);
            look::slab(c, r, color, 5.0);
            look::banner(c, &mut cx.fonts, "SCREEN DELAY", vec2(r.x + 34.0, r.y + 30.0), 1.0, color);
            self.ruler(cx, c, Rect::new(r.x + 90.0, 500.0, r.w - 180.0, 6.0));
            return self.verdict(cx, c, 700.0, "notes", cx.settings.video_offset);
        }
        let r = Rect::new(400.0, 150.0, 1120.0, 220.0);
        look::slab(c, r, color, 5.0);
        look::banner(c, &mut cx.fonts, "SCREEN DELAY", vec2(r.x + 34.0, r.y + 30.0), 1.0, color);
        let words = "No sound now. Press green when a note is on its button.";
        say(c, cx, 278.0, 32.0, theme::TEXT, words);
        self.boxes(c, 326.0);
    }

    /// One for each press that counts.
    fn boxes(&self, c: &mut Canvas, y: f32) {
        let (warmup, needed) = self.needed();
        let done = self.taps.len().saturating_sub(warmup);
        for i in 0..needed {
            let r = Rect::centered(vec2(960.0 + (i as f32 - (needed - 1) as f32 / 2.0) * 40.0, y), 28.0, 28.0);
            let k = if i + 1 == done { Ease::OutBack.at(self.flash.t * 5.0) } else { 1.0 };
            c.rect(r, 4.0, rgba(0xffffff, 0.07));
            if i < done {
                c.rect(Rect::centered(r.center(), 28.0 * k, 28.0 * k), 4.0, theme::LIME);
            }
        }
    }

    /// Where the presses landed.
    fn ruler(&self, cx: &mut Cx, c: &mut Canvas, r: Rect) {
        const STEP: f32 = 75.0;
        c.rect(r, 3.0, rgb(0x3a3a3a));
        for i in -2..=2 {
            let x = r.center().x + i as f32 * r.w / 4.0;
            c.rect(Rect::new(x - 1.5, r.y - 30.0, 3.0, 66.0), 0.0, if i == 0 { rgb(0xb0b0b0) } else { rgb(0x4a4a4a) });
            let ms = signed(i as f32 * STEP);
            c.text(&mut cx.fonts, Face::Regular, &ms, vec2(x, r.y + 72.0), 22.0, Align::Center, theme::MUTED);
        }
        let warmup = self.needed().0;
        for (i, ms) in self.taps.iter().enumerate() {
            let last = i + 1 == self.taps.len();
            let x = r.center().x + (ms / (2.0 * STEP)).clamp(-1.0, 1.0) * r.w / 2.0;
            let color = if i < warmup { rgb(0x666666) } else { theme::LIME };
            let grow = if last { 1.0 + self.flash.pulse(0.0, 0.3) } else { 1.0 };
            c.circle(
                vec2(x, r.y + 3.0),
                9.0 * grow,
                Paint::from(color.fade(if last { 1.0 } else { 0.55 }))
                    .glow(if last { 16.0 } else { 0.0 }, color.fade(0.6)),
            );
        }
    }

    /// The result, if there is one. `now` is the current setting.
    fn verdict(&self, cx: &mut Cx, c: &mut Canvas, y: f32, target: &str, now: f32) {
        match self.result {
            Some(Outcome::Offset(ms)) => {
                let number = format!("{} ms", signed(ms));
                theme::label(c, &mut cx.fonts, &number, vec2(960.0, y), 84.0, Align::Center, Color::WHITE);
                say(c, cx, y + 55.0, 30.0, theme::MUTED, &format!("Your taps landed this far from the {target}."));
                say(c, cx, y + 95.0, 30.0, theme::MUTED, &format!("The current setting is {} ms.", signed(now)));
            }
            Some(Outcome::Unsteady) => {
                let words = "Those taps were too far apart to measure. Press green to try again.";
                say(c, cx, y, 32.0, theme::LIME, words);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_input::Source;

    #[test]
    fn each_step_sets_its_own_delay_and_can_be_skipped() {
        let root = std::env::temp_dir().join(format!("djclone-calibrate-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        cx.settings.audio_offset = 12.0;
        let mut s = Calibrate::new();
        s.start(&mut cx);
        assert!(matches!(s.nav(&mut cx, Nav::Alt), Go::Stay), "skipping the sound goes on to the screen");
        s.falling = Some(Falling::new(&cx.settings, 0.0));
        let mut press = |s: &mut Calibrate, time| {
            for down in [true, false] {
                let kind = Kind::Button { button: Button::Green, down };
                s.input(&mut cx, &Event { time, source: Source::Keyboard, kind });
            }
        };
        press(&mut s, 0.5);
        assert!(s.taps.is_empty(), "no note was near");
        for i in 0..NOTES {
            assert_eq!(s.result, None);
            press(&mut s, 3.0 + 1.2 * i as f64 + [0.055, 0.065][i % 2]);
        }
        assert_eq!(s.result, Some(Outcome::Offset(60.0)));
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Stay), "the last press does not save");
        s.flash.tick(1.0);
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Pop));
        assert_eq!((cx.settings.audio_offset, cx.settings.video_offset), (12.0, 60.0));

        let mut s = Calibrate::new();
        s.nav(&mut cx, Nav::Alt);
        assert!(matches!(s.nav(&mut cx, Nav::Alt), Go::Pop), "skipping both leaves everything as it was");
        assert_eq!((cx.settings.audio_offset, cx.settings.video_offset), (12.0, 60.0));
        _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stray_taps_are_ignored_and_chaos_is_refused() {
        let mut taps = vec![22.0; 14];
        taps.extend([-280.0, 250.0]);
        assert_eq!(judge(&taps), Outcome::Offset(22.0));
        let chaos: Vec<f32> = (0..16).map(|i| (i * 83 % 500) as f32 - 250.0).collect();
        assert_eq!(judge(&chaos), Outcome::Unsteady);
    }
}
