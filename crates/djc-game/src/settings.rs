//! Player preferences, saved as `userdata/settings.json`.

use djc_audio::Backend;
use djc_core::{Difficulty, Power};
use djc_gfx::Sync;
use djc_input::{InputConfig, Mouse};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    Shared,
    Exclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameSync {
    Off,
    Fast,
    On,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub player: String,
    pub output: Output,
    /// How late the player hears the song compared with what Windows reports, in milliseconds.
    pub audio_offset: f32,
    /// Extra delay of the display, in milliseconds.
    pub video_offset: f32,
    pub master: f32,
    pub music: f32,
    pub sfx: f32,
    pub menu_music: bool,
    pub lane_speed: f32,
    pub sync: FrameSync,
    /// Draw on the fastest graphics chip even if another one drives the display.
    pub fastest_chip: bool,
    pub fullscreen: bool,
    /// Show the street behind the menus.
    pub street: bool,
    /// Show it behind the highway too, at night.
    pub backdrop: bool,
    pub show_fps: bool,
    /// Look for a new version of the game at the start.
    pub updates: bool,
    pub difficulty: Difficulty,
    /// Of the computer in battles, from 0 to 4.
    pub skill: u8,
    /// The power deck for the campaign and for battles with them.
    pub deck: Option<Power>,
    pub input: InputConfig,
    /// The last change of the keys that the player knows about, see [`Settings::KEYS`]. Older files have none.
    #[serde(default = "no_keys")]
    pub keys_known: u8,
}

fn no_keys() -> u8 {
    0
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            player: "PLAYER".into(),
            output: Output::Shared,
            audio_offset: 0.0,
            video_offset: 0.0,
            master: 0.8,
            music: 0.9,
            sfx: 0.7,
            menu_music: true,
            lane_speed: 1.0,
            sync: FrameSync::Fast,
            fastest_chip: false,
            fullscreen: true,
            street: true,
            backdrop: true,
            show_fps: false,
            updates: true,
            difficulty: Difficulty::Medium,
            skill: 1,
            deck: None,
            input: InputConfig::default(),
            keys_known: Self::KEYS,
        }
    }
}

impl Settings {
    /// Limit for both delays, in milliseconds.
    pub const MOST_DELAY: f32 = 300.0;
    /// 1: the crossfader has a key for each position. Raise it to tell players with keys of their own about a change.
    pub const KEYS: u8 = 1;

    /// A missing file means defaults. A broken one is renamed, so nothing is lost.
    pub fn load(path: &Path) -> Self {
        if !path.exists() {
            return Self::default();
        }
        djc_song::read_json::<Self>(path).map(Self::sane).unwrap_or_else(|e| {
            log::error!("settings could not be read ({e}); using defaults");
            _ = std::fs::rename(path, path.with_extension("damaged.json"));
            Self::default()
        })
    }

    pub fn save(&self, path: &Path) {
        if let Err(e) = djc_song::write_json(path, self) {
            log::error!("settings could not be saved: {e}");
        }
    }

    /// Clamps values, since the file may have been edited by hand.
    fn sane(mut self) -> Self {
        let fix =
            |v: &mut f32, lo: f32, hi: f32, default: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { default };
        fix(&mut self.audio_offset, -Self::MOST_DELAY, Self::MOST_DELAY, 0.0);
        fix(&mut self.video_offset, -Self::MOST_DELAY, Self::MOST_DELAY, 0.0);
        fix(&mut self.master, 0.0, 1.0, 0.8);
        fix(&mut self.music, 0.0, 1.0, 0.9);
        fix(&mut self.sfx, 0.0, 1.0, 0.7);
        fix(&mut self.lane_speed, 0.5, 2.5, 1.0);
        fix(&mut self.input.mouse.sensitivity, Mouse::LEAST, Mouse::MOST, 1.0);
        self.input.bindings = std::mem::take(&mut self.input.bindings).sane(self.input.fader_keys);
        if !self.input.own_keys() {
            self.keys_known = Self::KEYS;
        }
        self.skill = self.skill.min(crate::screens::SKILLS - 1);
        self.player = self.player.trim().chars().take(10).collect();
        if self.player.is_empty() {
            self.player = "PLAYER".into();
        }
        self
    }

    #[cfg(test)]
    pub fn parse(file: &str) -> Self {
        serde_json::from_str::<Self>(file).unwrap().sane()
    }

    pub fn backend(&self) -> Backend {
        match self.output {
            Output::Shared => Backend::Shared,
            Output::Exclusive => Backend::Exclusive,
        }
    }
    pub fn sync(&self) -> Sync {
        match self.sync {
            FrameSync::Off => Sync::Off,
            FrameSync::Fast => Sync::Fast,
            FrameSync::On => Sync::On,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_input::{Control, FaderKeys, code};

    #[test]
    fn old_and_odd_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"player":"  ","lane_speed":99,"unknown":1}"#).unwrap();
        let s = s.sane();
        assert_eq!((s.player.as_str(), s.lane_speed, s.master), ("PLAYER", 2.5, 0.8));
        // Before keys could be chosen they were saved as a list, which every player has. It counts for nothing now.
        let old = r#"{"master":0.5,"input":{"flipped":true,"keys":[[65,{"button":"green"}],[74,{"platter":-6}]]}}"#;
        let s = serde_json::from_str::<Settings>(old).unwrap().sane();
        assert_eq!((s.master, s.input.flipped, s.input.bindings), (0.5, true, djc_input::KeyMap::default()));
        // Nobody had chosen the style that every file had, so it makes way for the new one. Others stay.
        let style = |name: &str| {
            let file = format!(r#"{{"input":{{"fader_keys":"{name}","bindings":{{"euphoria":87}}}}}}"#);
            let s = serde_json::from_str::<Settings>(&file).unwrap().sane();
            (s.input.fader_keys, s.input.code(Control::FaderMiddle), s.input.code(Control::Euphoria))
        };
        assert_eq!(style("tap"), (FaderKeys::Three, Some(b'W'), Some(code::SPACE)));
        assert_eq!(style("two"), (FaderKeys::Two, None, Some(b'W')));
        assert_eq!(style("hold"), (FaderKeys::Hold, None, Some(b'W')));
        let all = serde_json::to_string(&Settings::default()).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&all).unwrap(), Settings::default());
    }
}
