use super::{Calibrate, DeckTest, List, Patch, ToolsScreen};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::settings::{FrameSync, Output, Settings};
use crate::street::Spot;
use crate::theme;
use djc_ui::anim::{Ease, Spring, Timeline};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Paint, Rect, ShapeKind, rgb, rgba, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Name,
    Master,
    Music,
    Sfx,
    Tune,
    Output,
    Calibrate,
    AudioOffset,
    VideoOffset,
    LaneSpeed,
    Updates,
    Fullscreen,
    Street,
    Backdrop,
    Sync,
    Chip,
    Fps,
    Keys,
    Flipped,
    InvertPlatter,
    InvertFader,
    Test,
    Tools,
}

use Item::*;
const SECTIONS: [(&str, &[Item]); 7] = [
    ("Player", &[Name, LaneSpeed, Updates]),
    ("Sound", &[Master, Music, Sfx, Tune, Output]),
    ("Timing", &[Calibrate, AudioOffset, VideoOffset]),
    ("Display", &[Fullscreen, Street, Backdrop, Sync, Chip, Fps]),
    ("Controls", &[Keys]),
    ("Turntable", &[Flipped, InvertPlatter, InvertFader, Test]),
    ("Editor", &[Tools]),
];
const LETTERS: &str = " ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.!";
const NAME_LENGTH: usize = 10;
const PITCH: f32 = 58.0;
/// Height of a section heading, and the gap above all but the first.
const HEADING: f32 = 54.0;
const GAP: f32 = 26.0;
/// Panel (x, width), section index, scrolling list.
const PANEL: (f32, f32) = (260.0, 1400.0);
const INDEX: Rect = Rect { x: 270.0, y: 296.0, w: 300.0, h: 0.0 };
const VIEW: Rect = Rect { x: 600.0, y: 284.0, w: 1050.0, h: 654.0 };

pub struct SettingsScreen {
    /// Name and first item of each section.
    sections: Vec<(&'static str, usize)>,
    items: Vec<Item>,
    /// Top of each item in the list.
    places: Vec<f32>,
    list: List,
    /// Position of the index marker, in sections.
    marker: Spring,
    t: Timeline,
    /// Index of the letter being changed in the name.
    editing: Option<usize>,
    clicked: bool,
    in_song: bool,
}

impl SettingsScreen {
    pub fn new() -> Self {
        Self::with(false, |_| true)
    }

    /// Without the items that would interrupt a paused song.
    pub fn during_song() -> Self {
        Self::with(true, |i| !matches!(i, Output | Tune | Calibrate | Name | Updates | Tools))
    }

    fn with(in_song: bool, keep: impl Fn(Item) -> bool) -> Self {
        let (mut sections, mut items, mut places, mut y) = (vec![], vec![], vec![], 0.0);
        for (name, all) in SECTIONS {
            let kept: Vec<Item> = all.iter().copied().filter(|&i| keep(i)).collect();
            if kept.is_empty() {
                continue;
            }
            if !items.is_empty() {
                y += GAP;
            }
            sections.push((name, items.len()));
            y += HEADING;
            for i in kept {
                items.push(i);
                places.push(y);
                y += PITCH;
            }
        }
        Self {
            list: List::new(items.len()),
            sections,
            items,
            places,
            marker: Spring::new(0.0, 6.5, 0.85),
            t: Timeline::default(),
            editing: None,
            clicked: false,
            in_song,
        }
    }

    /// Section of the highlighted item.
    fn section(&self) -> usize {
        self.sections.partition_point(|s| s.1 <= self.list.index) - 1
    }

    fn go_to(&mut self, cx: &mut Cx, section: usize) {
        self.list.index = self.sections[section % self.sections.len()].1;
        cx.play_sfx(|s| &s.tick);
    }

    /// Interpolated y of a fractional row.
    fn place(&self, row: f32) -> f32 {
        let i = (row.max(0.0) as usize).min(self.places.len() - 1);
        let next = (i + 1).min(self.places.len() - 1);
        self.places[i] + (self.places[next] - self.places[i]) * (row - i as f32).clamp(0.0, 1.0)
    }

    fn item(&self) -> Item {
        self.items[self.list.index]
    }

    /// `d` is -1 or 1.
    fn adjust(&self, cx: &mut Cx, d: f32) {
        let s = &mut cx.settings;
        let percent = |v: &mut f32| *v = ((*v * 20.0).round() + d).clamp(0.0, 20.0) / 20.0;
        match self.item() {
            Master => percent(&mut s.master),
            Music => percent(&mut s.music),
            Sfx => percent(&mut s.sfx),
            AudioOffset => s.audio_offset = (s.audio_offset + d).clamp(-Settings::MOST_DELAY, Settings::MOST_DELAY),
            VideoOffset => s.video_offset = (s.video_offset + d).clamp(-Settings::MOST_DELAY, Settings::MOST_DELAY),
            LaneSpeed => s.lane_speed = (((s.lane_speed * 20.0).round() + d) / 20.0).clamp(0.5, 2.5),
            Output => s.output = if s.output == Output::Shared { Output::Exclusive } else { Output::Shared },
            Fullscreen => s.fullscreen = !s.fullscreen,
            Tune => s.menu_music ^= true,
            Street => s.street ^= true,
            Backdrop => s.backdrop ^= true,
            Chip => s.fastest_chip = !s.fastest_chip,
            Fps => s.show_fps = !s.show_fps,
            Updates => s.updates ^= true,
            Flipped => s.input.flipped ^= true,
            InvertPlatter => s.input.calibration.invert_platter ^= true,
            InvertFader => s.input.calibration.invert_fader ^= true,
            Sync => {
                let all = [FrameSync::Off, FrameSync::Fast, FrameSync::On];
                let i = all.iter().position(|x| *x == s.sync).unwrap_or(1) as i32;
                s.sync = all[(i + d as i32).rem_euclid(3) as usize];
            }
            Name | Calibrate | Keys | Test | Tools => return,
        }
        match self.item() {
            Master | Music | Sfx => cx.apply_volumes(),
            Output => cx.reopen_audio(),
            Updates => cx.look_for_updates(),
            Fullscreen | Sync => cx.display_changed = true,
            Flipped | InvertPlatter | InvertFader => cx.input.configure(cx.settings.input.clone()),
            _ => {}
        }
        cx.play_sfx(|s| &s.tick);
    }

    fn describe(item: Item, cx: &Cx) -> (&'static str, String, String) {
        let s = &cx.settings;
        let yes = |b: bool| if b { "On" } else { "Off" }.to_owned();
        let percent = |v: f32| format!("{:.0}%", v * 100.0);
        let ms = |v: f32| format!("{v:+.0} ms");
        let info = cx.audio.info();
        match item {
            Name => ("Player name", s.player.clone(), "Confirm to edit, then pick letters with up and down.".into()),
            Master => ("Master volume", percent(s.master), String::new()),
            Music => ("Music volume", percent(s.music), String::new()),
            Sfx => ("Effects volume", percent(s.sfx), "Menu sounds and feedback.".into()),
            Tune => ("Menu music", yes(s.menu_music), String::new()),
            Output => (
                "Sound output",
                if s.output == Output::Shared { "Shared" } else { "Exclusive" }.into(),
                format!("Exclusive has the lowest delay but silences other programs. Now: {}, {:.1} ms blocks, {:.1} ms queued.", info.description, info.period_ms, info.queued_ms),
            ),
            Calibrate => ("Calibrate timing", "Start".into(), "Finds the delay of your sound, then of your screen. Do this after changing headphones, speakers or display.".into()),
            AudioOffset => ("Audio delay", ms(s.audio_offset), "Raise this if you have to press late for a hit to count. Calibration sets it for you.".into()),
            VideoOffset => ("Screen delay", ms(s.video_offset), "Raise this if notes reach the buttons after you hear them. Calibration sets it for you.".into()),
            LaneSpeed => ("Lane speed", format!("{:.2}x", s.lane_speed), "It does not change the song or scoring.".into()),
            Updates => ("Look for updates", yes(s.updates), String::new()),
            Fullscreen => ("Fullscreen", yes(s.fullscreen), String::new()),
            Backdrop => ("Background in songs", yes(s.backdrop), "The street at night, behind the highway. Off is plain black.".into()),
            Street => ("3D background", yes(s.street), "Turn this off if the menus stutter.".into()),
            Sync => (
                "Frame sync",
                ["Off", "Fast", "On"][s.sync as usize].into(),
                "Fast shows the newest frame without tearing. Off is quickest but can tear. On saves power and adds delay.".into(),
            ),
            Chip => (
                "Graphics chip",
                if s.fastest_chip { "Fastest" } else { "Display's own" }.into(),
                "On laptops with two chips, the display's own avoids copying each frame. Takes effect the next time you start the game.".into(),
            ),
            Fps => ("Show frame rate", yes(s.show_fps), String::new()),
            Keys => ("Keyboard and mouse", "Open".into(), String::new()),
            Flipped => ("Flipped buttons", yes(s.input.flipped), "For a platter turned around, with its buttons on the right. Mirrors the highway, and turns platter and crossfader to match.".into()),
            InvertPlatter => ("Reverse platter", yes(s.input.calibration.invert_platter), "Turn this on if the platter runs the wrong way on the test screen.".into()),
            InvertFader => ("Reverse crossfader", yes(s.input.calibration.invert_fader), "Turn this on if left and right are swapped on the test screen.".into()),
            Test => ("Test turntable", "Open".into(), String::new()),
            Tools => ("Editor tools", "Open".into(), "Finding beats and splitting songs into stems.".into()),
        }
    }

    fn edit_name(&mut self, cx: &mut Cx, at: usize, nav: Nav) {
        let mut name: Vec<char> = cx.settings.player.chars().collect();
        name.resize(at + 1, ' ');
        let letters: Vec<char> = LETTERS.chars().collect();
        let i = letters.iter().position(|c| *c == name[at].to_ascii_uppercase()).unwrap_or(0);
        let turn = |d: usize| letters[(i + d) % letters.len()];
        match nav {
            Nav::Up => name[at] = turn(letters.len() - 1),
            Nav::Down => name[at] = turn(1),
            Nav::Right | Nav::Confirm if at + 1 < NAME_LENGTH && name[at] != ' ' => self.editing = Some(at + 1),
            Nav::Left | Nav::Back if at > 0 => {
                name.truncate(at);
                self.editing = Some(at - 1);
            }
            Nav::Confirm | Nav::Start | Nav::Back => self.editing = None,
            _ => return,
        }
        cx.play_sfx(|s| &s.tick);
        cx.settings.player = name.into_iter().collect();
        if self.editing.is_none() {
            let trimmed = cx.settings.player.trim().to_owned();
            cx.settings.player = if trimmed.is_empty() { "PLAYER".into() } else { trimmed };
        }
    }
}

impl Screen for SettingsScreen {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if let Some(at) = self.editing {
            self.edit_name(cx, at, nav);
            return Go::Stay;
        }
        self.list.nav(cx, nav);
        match nav {
            Nav::Left => self.adjust(cx, -1.0),
            Nav::Right => self.adjust(cx, 1.0),
            Nav::Alt => self.go_to(cx, self.section() + 1),
            Nav::Back => {
                cx.save_settings();
                return super::pop(cx);
            }
            Nav::Confirm => match self.item() {
                Name => {
                    self.editing = Some(cx.settings.player.chars().count().saturating_sub(1));
                    cx.play_sfx(|s| &s.confirm);
                }
                Calibrate => {
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(Calibrate::new()));
                }
                Keys => {
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(Patch::new(cx, self.in_song)));
                }
                Test => {
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(DeckTest::new(cx.settings.input.flipped)));
                }
                Tools => {
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(ToolsScreen::new(cx)));
                }
                Master | Music | Sfx | AudioOffset | VideoOffset | LaneSpeed => {}
                _ => self.adjust(cx, 1.0),
            },
            _ => {}
        }
        Go::Stay
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        self.marker.target = self.section() as f32;
        self.marker.tick(dt);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let (x, w) = PANEL;
        let t = self.t;
        look::board(cx, c, Spot::Settings, (x, w), "SETTINGS", -0.07, &t, |cx, c| self.draw_board(cx, c));
        look::hints(
            cx,
            c,
            &[
                ("SELECT", theme::GREEN, "Enter"),
                ("BACK", theme::RED, "Esc"),
                ("NEXT SECTION", theme::BLUE, look::BLUE_KEY),
            ],
        );
    }
}

impl SettingsScreen {
    fn draw_board(&mut self, cx: &mut Cx, c: &mut Canvas) {
        self.draw_index(cx, c);

        let bar = self.place(self.list.position());
        let length = self.places.last().map_or(0.0, |y| y + PITCH);
        let most = (length - VIEW.h).max(0.0);
        let scroll = (bar + PITCH / 2.0 - VIEW.h / 2.0).clamp(0.0, most);
        self.mouse(cx, scroll);
        c.scope(|c| {
            // Brush strokes reach past their row.
            c.clip(Rect::new(VIEW.x - 24.0, VIEW.y, VIEW.w + 60.0, VIEW.h));
            c.translate(VIEW.x, VIEW.y - scroll);
            for (s, &(name, first)) in self.sections.iter().enumerate() {
                let base = self.places[first] - 16.0;
                let near = (1.0 - (self.marker.value - s as f32).abs()).clamp(0.0, 1.0);
                look::letters(
                    c,
                    &mut cx.fonts,
                    &name.to_uppercase(),
                    vec2(20.0, base),
                    38.0,
                    Align::Left,
                    look::PAPER.scale(0.6).mix(look::ACID, near),
                );
                c.rect(Rect::new(20.0, base + 12.0, VIEW.w - 40.0, 2.0), 0.0, rgba(0xffffff, 0.10));
            }
            look::mark(c, Rect::new(24.0, bar, VIEW.w - 80.0, PITCH - 6.0), self.list.index as f32, self.list.since);
            for i in 0..self.items.len() {
                let k = self.t.stagger(i, 0.02, 0.02, 0.3, Ease::OutQuint);
                c.scope(|c| {
                    c.fade(k).translate(-40.0 * (1.0 - k), 0.0);
                    self.draw_item(cx, c, i);
                });
            }
        });
        look::scrollbar(c, VIEW, length, scroll);
        c.rect(Rect::new(VIEW.x, VIEW.bottom() + 4.0, VIEW.w, 2.0), 0.0, rgba(0xffffff, 0.10));
        let help = Self::describe(self.item(), cx).2;
        for (i, line) in cx.fonts.wrap(Face::Regular, &help, 25.0, VIEW.w - 40.0).iter().take(2).enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                line,
                vec2(VIEW.x + 20.0, 976.0 + 30.0 * i as f32),
                25.0,
                Align::Left,
                Paint::from(rgb(0xc4c4c4)),
            );
        }
    }
}

/// Right edge of the values, from the left of the list.
const VALUE: f32 = VIEW.w - 78.0;
const LEVEL: Rect = Rect { x: 690.0, y: 20.0, w: 210.0, h: 12.0 };

impl SettingsScreen {
    /// X of the arrows left and right of the value or its bar.
    fn arrows(item: Item, cx: &mut Cx) -> Option<(f32, f32)> {
        let value = Self::describe(item, cx).1;
        let from =
            if Self::level(item, cx).is_some() { LEVEL.x } else { VALUE - cx.fonts.width(Face::Bold, &value, 32.0) };
        (!matches!(item, Name | Calibrate | Keys | Test | Tools)).then_some((from - 28.0, VALUE + 34.0))
    }

    fn level(item: Item, cx: &mut Cx) -> Option<&mut f32> {
        Some(match item {
            Master => &mut cx.settings.master,
            Music => &mut cx.settings.music,
            Sfx => &mut cx.settings.sfx,
            _ => return None,
        })
    }

    fn draw_index(&mut self, cx: &mut Cx, c: &mut Canvas) {
        const STEP: f32 = 64.0;
        c.rect(Rect::new(INDEX.right() + 10.0, VIEW.y, 2.0, 740.0), 0.0, rgba(0xffffff, 0.10));
        look::stroke(
            c,
            Rect::new(INDEX.x - 8.0, INDEX.y + self.marker.value * STEP - 5.0, INDEX.w + 26.0, STEP),
            14.0,
            1.0,
            look::ACID,
            look::ACID.scale(0.86),
        );
        for s in 0..self.sections.len() {
            let r = Rect::new(INDEX.x + 14.0, INDEX.y + s as f32 * STEP, INDEX.w - 14.0, STEP - 10.0);
            let touch = cx.desk.touch(Id::new(("section", s)), r);
            if touch.hover {
                cx.desk.cursor = Cursor::Hand;
            }
            if touch.clicked && self.editing.is_none() {
                self.go_to(cx, s);
            }
            let near = (1.0 - (self.marker.value - s as f32).abs()).clamp(0.0, 1.0);
            let color = if touch.hover { Color::WHITE } else { look::PAPER.scale(0.72) }.mix(theme::INK, near);
            c.text(
                &mut cx.fonts,
                Face::Poster,
                &self.sections[s].0.to_uppercase(),
                vec2(r.x + 18.0, r.y + 42.0),
                38.0,
                Align::Left,
                color,
            );
        }
    }

    fn mouse(&mut self, cx: &mut Cx, scroll: f32) {
        if self.editing.is_some() {
            return;
        }
        let at = cx.desk.pointer - vec2(VIEW.x, VIEW.y - scroll);
        let row = self.places.iter().position(|&y| (y..y + PITCH).contains(&at.y));
        let touch = cx.desk.touch(Id::new("settings"), VIEW);
        if let (Some(i), true) = (row, touch.hover) {
            cx.desk.cursor = Cursor::Hand;
            if (cx.desk.still == 0.0 && !touch.held || touch.started) && self.list.index != i {
                self.list.index = i;
                cx.play_sfx(|s| &s.tick);
            }
        }
        let item = self.item();
        // Once grabbed, a level follows the mouse everywhere.
        if touch.held
            && (LEVEL.x - 14.0..LEVEL.right() + 14.0).contains(&at.x)
            && let Some(v) = Self::level(item, cx)
        {
            *v = (((at.x - LEVEL.x) / LEVEL.w).clamp(0.0, 1.0) * 20.0).round() / 20.0;
            cx.apply_volumes();
        } else if touch.clicked && row == Some(self.list.index) {
            match Self::arrows(item, cx) {
                Some((l, _)) if (l - 26.0..l + 18.0).contains(&at.x) => self.adjust(cx, -1.0),
                Some((_, r)) if at.x > r - 18.0 => self.adjust(cx, 1.0),
                _ => self.clicked = true,
            }
        }
        let notches = cx.desk.wheel_over(VIEW);
        if notches != 0.0 {
            self.list.index =
                (self.list.index as f32 - notches).round().clamp(0.0, self.items.len() as f32 - 1.0) as usize;
        }
    }

    fn draw_item(&self, cx: &mut Cx, c: &mut Canvas, i: usize) {
        let item = self.items[i];
        let (name, mut value, _) = Self::describe(item, cx);
        let near = (1.0 - (self.list.position() - i as f32).abs()).clamp(0.0, 1.0);
        let base = self.places[i] + 37.0;
        let color = rgb(0xaaaaaa).mix(Color::WHITE, near);
        theme::label(c, &mut cx.fonts, name, vec2(20.0, base), 32.0, Align::Left, color);
        if let Some(v) = Self::level(item, cx) {
            let r = LEVEL.shift(0.0, self.places[i]);
            c.rect(r, 3.0, rgba(0, 0.55));
            c.rect(Rect::new(r.x, r.y, r.w * *v, r.h), 3.0, look::ACID.mix(Color::WHITE, 0.2 * near));
        }
        // Clickable arrows on everything that left and right change.
        let right = VALUE;
        if let (Some((l, r)), true) = (Self::arrows(item, cx), near > 0.01) {
            for (x, turn) in [(l, std::f32::consts::PI), (r, 0.0)] {
                let at = vec2(x, self.places[i] + 26.0);
                c.scope(|c| {
                    c.rotate_at(at, turn);
                    c.shape(
                        ShapeKind::Triangle,
                        Rect::centered(at, 16.0, 22.0),
                        1.0,
                        [0.0; 4],
                        Color::WHITE.fade(near),
                    );
                });
            }
        }
        if let (Name, Some(at)) = (item, self.editing) {
            // Underline the letter being changed, blinking.
            let full = cx.fonts.width(Face::Bold, &value, 32.0);
            let before: String = value.chars().take(at).collect();
            let left = right - full + cx.fonts.width(Face::Bold, &before, 32.0);
            let letter: String = value.chars().skip(at).take(1).collect();
            let lw = cx.fonts.width(Face::Bold, &letter, 32.0).max(12.0);
            if (cx.clock * 2.5).fract() < 0.65 {
                c.rect(Rect::new(left, base + 4.0, lw, 4.0), 0.0, theme::LIME);
            }
            if value.ends_with(' ') {
                value.push('\u{200a}');
            }
        }
        theme::label(c, &mut cx.fonts, &value, vec2(right, base), 32.0, Align::Right, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_in_one_section() {
        let all = SettingsScreen::new();
        assert_eq!((all.items.len(), all.sections.len()), (23, 7));
        for (i, item) in all.items.iter().enumerate() {
            assert!(!all.items[..i].contains(item));
        }
        assert!(all.places.windows(2).all(|p| p[1] - p[0] >= PITCH));
        // Sections may start with another item during a song.
        let some = SettingsScreen::during_song();
        assert_eq!(some.items.len(), 17);
        for (s, &(_, first)) in some.sections.iter().enumerate() {
            let mut at = SettingsScreen::during_song();
            at.list.index = first;
            assert_eq!(at.section(), s);
        }
    }
}
