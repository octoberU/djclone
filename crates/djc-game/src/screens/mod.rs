mod calibrate;
mod campaign;
mod credits;
mod deck;
mod decks;
mod duel;
mod duel_results;
mod edit;
pub mod editor;
mod keys_news;
mod menu;
mod new_song;
mod patch;
mod play;
mod results;
mod scores;
mod settings;
mod songs;
mod title;
mod tools;
mod tour;
mod update;
mod versus;
mod work;

pub use calibrate::Calibrate;
pub use campaign::CampaignScreen;
pub use credits::Credits;
pub use deck::DeckTest;
pub use decks::PowerDecks;
pub use duel::{Control, Duel, Player, Setup, mode_name};
pub use duel_results::DuelResults;
pub use edit::EditList;
pub use keys_news::KeysNews;
pub use menu::MainMenu;
pub use new_song::NewSong;
pub use patch::Patch;
pub use play::{Mode, Play};
pub use results::Results;
pub use scores::Scores;
pub use settings::SettingsScreen;
pub use songs::SongSelect;
pub use title::Title;
pub use tools::ToolsScreen;
pub use tour::{Levels, Venues, campaigns};
pub use update::{Stage as UpdateStage, UpdateScreen};
pub use versus::{SKILLS, Versus};

use crate::app::{Cx, Go, Nav};
use djc_ui::anim::{Ease, Spring};
use djc_ui::{Cursor, Id, Rect};

/// File types for the open dialog.
const AUDIO: [(&str, &str); 1] = [("Audio (MP3, WAV, FLAC, OGG)", "*.mp3;*.wav;*.flac;*.ogg")];

/// A vertical list with a highlight that slides between the rows.
pub struct List {
    pub index: usize,
    pub len: usize,
    bar: Spring,
    /// The previous row, the current one, and seconds since the change.
    was: usize,
    now: usize,
    pub since: f32,
}

impl List {
    pub fn new(len: usize) -> Self {
        Self { index: 0, len, bar: Spring::new(0.0, 6.5, 0.78), was: 0, now: 0, since: 9.0 }
    }
    /// Returns whether the selection changed. Wraps around.
    pub fn nav(&mut self, cx: &mut Cx, nav: Nav) -> bool {
        let step = match nav {
            Nav::Up => self.len.saturating_sub(1),
            Nav::Down => 1,
            _ => return false,
        };
        if self.len < 2 {
            return false;
        }
        self.index = (self.index + step) % self.len;
        cx.play_sfx(|s| &s.tick);
        true
    }
    /// Selects a row without any movement.
    pub fn jump(&mut self, row: usize) {
        (self.index, self.was, self.now) = (row, row, row);
        self.bar.snap(row as f32);
    }
    pub fn tick(&mut self, dt: f32) {
        self.bar.target = self.index as f32;
        self.bar.tick(dt);
        self.since += dt;
        if self.now != self.index {
            (self.was, self.now, self.since) = (self.now, self.index, 0.0);
        }
    }
    /// Animated position of the highlight, in rows.
    pub fn position(&self) -> f32 {
        self.bar.value
    }
    /// The previously highlighted row.
    pub fn left(&self) -> usize {
        self.was
    }
    /// Highlight strength of a row, 0 to 1.
    pub fn near(&self, row: usize) -> f32 {
        let k = Ease::OutQuint.at(self.since / 0.22);
        if row == self.now {
            k
        } else if row == self.was {
            1.0 - k
        } else {
            0.0
        }
    }
    /// Rows scrolled out above. Keeps the highlight near the middle.
    pub fn scroll(&self, visible: usize) -> f32 {
        (self.position() - (visible as f32 - 1.0) / 2.0).clamp(0.0, (self.len as f32 - visible as f32).max(0.0))
    }
    /// `y` is the top of the first row. Returns whether a row was clicked.
    /// Only a moving pointer selects, so a resting one does not fight the keys.
    pub fn mouse(&mut self, cx: &mut Cx, view: Rect, y: f32, pitch: f32) -> bool {
        let row = ((cx.desk.pointer.y - y) / pitch).floor();
        self.mouse_row(cx, view, (row >= 0.0).then_some(row as usize))
    }
    /// Lists with dividers supply the song under the pointer, or None in a gap.
    fn mouse_row(&mut self, cx: &mut Cx, view: Rect, row: Option<usize>) -> bool {
        let row = row.filter(|&i| i < self.len && cx.desk.over(view));
        let touch = cx.desk.touch(Id::new("list"), view);
        if let Some(row) = row {
            cx.desk.cursor = Cursor::Hand;
            if (cx.desk.still == 0.0 || touch.started) && self.index != row {
                self.index = row;
                cx.play_sfx(|s| &s.tick);
            }
        }
        let notches = cx.desk.wheel_over(view);
        if notches != 0.0 {
            self.index = (self.index as f32 - notches).round().clamp(0.0, self.len.saturating_sub(1) as f32) as usize;
        }
        touch.clicked && row.is_some()
    }
}

pub fn pop(cx: &mut Cx) -> Go {
    cx.play_sfx(|s| &s.back);
    Go::Pop
}
