//! What the keys and the mouse do. Keys are named by the virtual-key codes of Windows, on every system.

use crate::Button;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Button(Button),
    /// Moves the fader to that side, see [`FaderKeys`].
    Fader(f32),
    /// Turns the effects dial.
    Effects(f32),
}

/// Everything in a song that the player can put on a key of their choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Green,
    Red,
    Blue,
    FaderLeft,
    FaderRight,
    EffectsLeft,
    EffectsRight,
    Euphoria,
    Rewind,
    Pause,
}

impl Control {
    /// From left to right on the picture of the mixer. Their first keys lie in much the same order, so that few
    /// cables cross.
    pub const ALL: [Self; 10] = [
        Self::Pause,
        Self::FaderLeft,
        Self::FaderRight,
        Self::Green,
        Self::Red,
        Self::Blue,
        Self::EffectsLeft,
        Self::EffectsRight,
        Self::Euphoria,
        Self::Rewind,
    ];

    pub fn key(self) -> Key {
        match self {
            Self::Green => Key::Button(Button::Green),
            Self::Red => Key::Button(Button::Red),
            Self::Blue => Key::Button(Button::Blue),
            Self::FaderLeft => Key::Fader(-1.0),
            Self::FaderRight => Key::Fader(1.0),
            Self::EffectsLeft => Key::Effects(-1.0),
            Self::EffectsRight => Key::Effects(1.0),
            Self::Euphoria => Key::Button(Button::Euphoria),
            Self::Rewind => Key::Button(Button::Rewind),
            Self::Pause => Key::Button(Button::Start),
        }
    }

    fn default_code(self) -> u8 {
        match self {
            Self::Green => b'A',
            Self::Red => b'S',
            Self::Blue => b'D',
            Self::FaderLeft => b'Q',
            Self::FaderRight => b'E',
            Self::EffectsLeft => b'Z',
            Self::EffectsRight => b'C',
            Self::Euphoria => b'W',
            Self::Rewind => b'R',
            Self::Pause => code::ESCAPE,
        }
    }
}

pub mod code {
    pub const LEFT_BUTTON: u8 = 0x01;
    pub const RIGHT_BUTTON: u8 = 0x02;
    pub const MIDDLE_BUTTON: u8 = 0x04;
    pub const SIDE_BACK: u8 = 0x05;
    pub const SIDE_FORWARD: u8 = 0x06;
    /// Windows leaves these two undefined.
    pub const WHEEL_UP: u8 = 0x0e;
    pub const WHEEL_DOWN: u8 = 0x0f;
    pub const ESCAPE: u8 = 0x1b;

    /// Whether it is on the mouse.
    pub fn mouse(code: u8) -> bool {
        matches!(code, LEFT_BUTTON | RIGHT_BUTTON | MIDDLE_BUTTON..=SIDE_FORWARD | WHEEL_UP | WHEEL_DOWN)
    }

    /// Whether a control can be put on it. Shift, control and alt count by side, and keys of the system do not.
    pub fn usable(code: u8) -> bool {
        mouse(code)
            || matches!(code, 0x08 | 0x09 | 0x0d | 0x14 | 0x1b | 0x20..=0x28 | 0x2d | 0x2e | 0x30..=0x39 | 0x41..=0x5a)
            || matches!(code, 0x60..=0x6b | 0x6d..=0x7b | 0xa0..=0xa5 | 0xba..=0xc0 | 0xdb..=0xde | 0xe2)
            // One more on British keyboards. Linux has the American places, where it does not exist.
            || (cfg!(windows) && code == 0xdf)
    }

    pub fn all() -> impl Iterator<Item = u8> {
        (1..=255).filter(|&c| usable(c))
    }

    /// The key that the player's keyboard has where an American one has `code`.
    pub fn at(code: u8) -> u8 {
        crate::devices::at(code)
    }

    /// Whether there is one more key beside the left shift, with the code `at(0xe2)`, and a tall enter key.
    pub fn european() -> bool {
        crate::devices::european()
    }

    /// What is printed on it.
    pub fn name(code: u8) -> String {
        let name = match code {
            LEFT_BUTTON => "Mouse 1",
            RIGHT_BUTTON => "Mouse 2",
            MIDDLE_BUTTON => "Mouse 3",
            SIDE_BACK => "Mouse 4",
            SIDE_FORWARD => "Mouse 5",
            WHEEL_UP => "Wheel up",
            WHEEL_DOWN => "Wheel down",
            0x08 => "Back",
            0x09 => "Tab",
            0x0d => "Enter",
            0x14 => "Caps",
            0x1b => "Esc",
            0x20 => "Space",
            0x21 => "PgUp",
            0x22 => "PgDn",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2d => "Ins",
            0x2e => "Del",
            0x30..=0x39 | 0x41..=0x5a => return (code as char).into(),
            0x60..=0x69 => return format!("Num {}", code - 0x60),
            0x6a => "Num *",
            0x6b => "Num +",
            0x6d => "Num -",
            0x6e => "Num .",
            0x6f => "Num /",
            0x70..=0x7b => return format!("F{}", code - 0x6f),
            0xa0 | 0xa1 => "Shift",
            0xa2 | 0xa3 => "Ctrl",
            0xa4 | 0xa5 => "Alt",
            _ => return crate::devices::letter(code).map_or_else(|| "?".into(), |c| c.to_uppercase().collect()),
        };
        name.into()
    }
}

/// These always work in menus, whatever the player put on them for songs.
const MENU: [(u8, Button); 7] = [
    (0x26, Button::Up),
    (0x28, Button::Down),
    (0x25, Button::Left),
    (0x27, Button::Right),
    (0x0d, Button::Confirm),
    (code::ESCAPE, Button::Back),
    (0x09, Button::Select),
];

fn menu(code: u8) -> Option<Key> {
    MENU.iter().find(|m| m.0 == code).map(|m| Key::Button(m.1))
}

/// The key of each control. No key has two.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyMap(BTreeMap<Control, u8>);

impl Default for KeyMap {
    fn default() -> Self {
        Self(Control::ALL.map(|c| (c, c.default_code())).into())
    }
}

impl KeyMap {
    pub fn code(&self, control: Control) -> Option<u8> {
        self.0.get(&control).copied()
    }

    pub fn control(&self, code: u8) -> Option<Control> {
        self.0.iter().find(|k| *k.1 == code).map(|k| *k.0)
    }

    /// Puts a control on a key. Another one that was there takes the old key of this one, and is returned.
    pub fn put(&mut self, control: Control, code: u8) -> Option<Control> {
        let other = self.control(code).filter(|c| *c != control);
        let old = self.0.insert(control, code);
        if let Some(other) = other {
            match old {
                Some(old) => self.0.insert(other, old),
                None => self.0.remove(&other),
            };
        }
        other
    }

    /// A file that was edited by hand can have anything in it. What makes no sense goes back to its first key, or to
    /// none if that one is taken.
    pub fn sane(mut self) -> Self {
        let mut taken = vec![];
        self.0.retain(|_, code| {
            let fine = code::usable(*code) && !taken.contains(code);
            taken.push(*code);
            fine
        });
        for c in Control::ALL {
            if self.code(c).is_none() && self.control(c.default_code()).is_none() {
                self.0.insert(c, c.default_code());
            }
        }
        self
    }

    /// The key of a control in menus. One that means something else there, or is on the mouse, gives way to another.
    pub fn in_menus(&self, control: Control) -> Option<u8> {
        let own = self.code(control).filter(|&c| !code::mouse(c) && menu(c).is_none());
        let free = |c: &u8| self.control(*c).is_none_or(|o| o == control);
        own.or_else(|| [control.default_code(), b'N', b'M', b'B'].into_iter().find(free))
    }

    /// What a key does when it goes down.
    pub(crate) fn find(&self, code: u8, hands: Hands) -> Option<Key> {
        let game = self.control(code).map(Control::key);
        match hands {
            Hands::Menu if code::mouse(code) => None,
            Hands::Menu | Hands::Binding => menu(code).or(game).or_else(|| {
                let blue = [Control::Blue, Control::Euphoria].into_iter().find(|&c| self.in_menus(c) == Some(code));
                blue.map(Control::key)
            }),
            Hands::Keys if code::mouse(code) => None,
            Hands::Keys | Hands::KeysAndMouse => game.or(menu(code)),
        }
    }

    /// Every key that can do something.
    pub(crate) fn watched(&self) -> Vec<u8> {
        let menus = [Control::Blue, Control::Euphoria].into_iter().filter_map(|c| self.in_menus(c));
        let mut all: Vec<u8> = self.0.values().copied().chain(MENU.map(|m| m.0)).chain(menus).collect();
        all.sort();
        all.dedup();
        all
    }
}

/// What keyboard and mouse are used for right now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Hands {
    /// The keys for menus come first, and the mouse is a pointer.
    #[default]
    Menu,
    /// A song. The player's own keys come first.
    Keys,
    /// The mouse also turns the platter.
    KeysAndMouse,
    /// As in menus, but the mouse turns the platter too, and every key is reported.
    Binding,
}

impl Hands {
    pub(crate) fn from(n: u8) -> Self {
        [Self::Menu, Self::Keys, Self::KeysAndMouse, Self::Binding][n as usize % 4]
    }
    pub fn mouse(self) -> bool {
        matches!(self, Self::KeysAndMouse | Self::Binding)
    }
}

/// How the keys move the crossfader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaderKeys {
    /// One position for each press, where it stays.
    #[default]
    Tap,
    /// To one side while held, and back to the middle.
    Hold,
}

/// The movements of the mouse that turn the platter forward. Both ways to rub work, see [`crate::Lean`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Forward {
    #[default]
    UpRight,
    UpLeft,
    DownRight,
    DownLeft,
}

impl Forward {
    pub const ALL: [Self; 4] = [Self::UpRight, Self::UpLeft, Self::DownRight, Self::DownLeft];

    pub fn up(self) -> bool {
        matches!(self, Self::UpRight | Self::UpLeft)
    }

    pub fn right(self) -> bool {
        matches!(self, Self::UpRight | Self::DownRight)
    }

    /// How much of a movement is forward, for a hand that rubs sideways or up and down. Y goes down.
    pub fn of(self, sideways: bool, x: f32, y: f32) -> f32 {
        match sideways {
            true if self.right() => x,
            true => -x,
            false if self.up() => -y,
            false => y,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mouse {
    pub sensitivity: f32,
    pub forward: Forward,
}

impl Default for Mouse {
    fn default() -> Self {
        Self { sensitivity: 1.0, forward: Forward::UpRight }
    }
}

impl Mouse {
    pub const LEAST: f32 = 0.2;
    pub const MOST: f32 = 5.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_are_taken_are_swapped() {
        let mut map = KeyMap::default();
        assert_eq!(map.put(Control::Green, b'G'), None);
        assert_eq!(map.control(b'A'), None);
        assert_eq!(map.put(Control::Green, b'S'), Some(Control::Red));
        assert_eq!((map.code(Control::Green), map.code(Control::Red)), (Some(b'S'), Some(b'G')));
        assert_eq!(map.put(Control::Green, b'S'), None, "onto itself");
        assert_eq!(map.code(Control::Green), Some(b'S'));
    }

    #[test]
    fn every_first_key_can_be_used_and_has_a_name() {
        let map = KeyMap::default();
        assert_eq!(map.0.len(), Control::ALL.len());
        for c in Control::ALL {
            assert_eq!(map.control(c.default_code()), Some(c), "{c:?} shares its key");
        }
        for c in map.watched().into_iter().chain(code::all()) {
            assert!(code::usable(c) && !code::name(c).is_empty(), "{c:#x}");
        }
        assert_eq!([b'A', 0x20, 0x70, 0x65, 0x01].map(code::name), ["A", "Space", "F1", "Num 5", "Mouse 1"]);
    }

    #[test]
    fn odd_files_are_put_right() {
        let map: KeyMap = serde_json::from_str(r#"{"green":83,"red":83,"blue":255,"pause":80}"#).unwrap();
        let map = map.sane();
        assert_eq!(map.code(Control::Green), Some(b'S'));
        assert_eq!(map.code(Control::Red), None, "its first key is taken");
        assert_eq!(map.code(Control::Blue), Some(b'D'));
        assert_eq!(map.code(Control::Pause), Some(b'P'));
        assert_eq!(map.code(Control::Euphoria), Some(b'W'));
        let text = serde_json::to_string(&KeyMap::default()).unwrap();
        assert_eq!(serde_json::from_str::<KeyMap>(&text).unwrap(), KeyMap::default());
    }

    #[test]
    fn menus_work_whatever_the_keys_are() {
        let button = |b| Some(Key::Button(b));
        let mut map = KeyMap::default();
        map.put(Control::Green, 0x25);
        map.put(Control::Blue, code::LEFT_BUTTON);
        map.put(Control::Red, b'D');
        assert_eq!(map.find(0x25, Hands::Menu), button(Button::Left));
        assert_eq!(map.find(0x25, Hands::Keys), button(Button::Green));
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::Menu), None, "that is a click");
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::Keys), None);
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::KeysAndMouse), button(Button::Blue));
        let blue = map.in_menus(Control::Blue).unwrap();
        assert_ne!(blue, b'D');
        assert!(map.watched().contains(&blue));
        assert_eq!(map.find(blue, Hands::Menu), button(Button::Blue));
        assert_eq!(map.find(blue, Hands::KeysAndMouse), None);
        assert_eq!(map.find(code::ESCAPE, Hands::Menu), button(Button::Back));
        assert_eq!(map.find(code::ESCAPE, Hands::Keys), button(Button::Start));
        map.put(Control::Pause, b'P');
        assert_eq!(map.find(code::ESCAPE, Hands::Keys), button(Button::Back), "still leaves the song");
    }
}
