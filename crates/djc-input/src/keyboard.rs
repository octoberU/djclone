//! What the keys and the mouse do. Keys are named by the virtual-key codes of Windows, on every system.

use crate::Button;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a key does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Button(Button),
    /// Moves the fader to that side, or to the middle for 0, see [`FaderKeys`].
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
    /// Only with [`FaderKeys::Three`].
    FaderMiddle,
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
    pub const ALL: [Self; 11] = [
        Self::Pause,
        Self::FaderLeft,
        Self::FaderMiddle,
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
            Self::FaderMiddle => Key::Fader(0.0),
            Self::FaderRight => Key::Fader(1.0),
            Self::EffectsLeft => Key::Effects(-1.0),
            Self::EffectsRight => Key::Effects(1.0),
            Self::Euphoria => Key::Button(Button::Euphoria),
            Self::Rewind => Key::Button(Button::Rewind),
            Self::Pause => Key::Button(Button::Start),
        }
    }

    /// Whether there is such a control. One that is not there keeps its key for later, but the key is free.
    pub fn used(self, style: FaderKeys) -> bool {
        self != Self::FaderMiddle || style == FaderKeys::Three
    }

    /// The crossfader is above the buttons: left of it over green, and right over blue.
    fn default_code(self) -> u8 {
        match self {
            Self::Green => b'A',
            Self::Red => b'S',
            Self::Blue => b'D',
            Self::FaderLeft => b'Q',
            Self::FaderMiddle => b'W',
            Self::FaderRight => b'E',
            Self::EffectsLeft => b'Z',
            Self::EffectsRight => b'C',
            Self::Euphoria => code::SPACE,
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
    pub const SPACE: u8 = 0x20;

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

    /// Where euphoria is while the middle of the crossfader has no key.
    const EUPHORIA_WITHOUT: u8 = b'W';

    /// Goes along with another way to move the crossfader. Keys that the player chose stay as they are.
    pub(crate) fn restyle(&mut self, to: FaderKeys) {
        let (middle, euphoria) = (self.code(Control::FaderMiddle), self.code(Control::Euphoria));
        let first = (Some(Control::FaderMiddle.default_code()), Some(Control::Euphoria.default_code()));
        if to == FaderKeys::Three {
            self.find_middle();
        } else if (middle, euphoria) == first {
            self.0.remove(&Control::FaderMiddle);
            self.0.insert(Control::Euphoria, Self::EUPHORIA_WITHOUT);
        }
    }

    /// The keys between those for left and right, if they are in one row, from the middle on.
    fn between(&self) -> Vec<u8> {
        let sides = (self.code(Control::FaderLeft), self.code(Control::FaderRight));
        let (Some(left), Some(right)) = sides else { return vec![] };
        // The arrows, whose middle is down.
        if (left, right) == (0x25, 0x27) {
            return vec![0x28, 0x26];
        }
        for row in [&b"1234567890"[..], b"QWERTYUIOP", b"ASDFGHJKL", b"ZXCVBNM"] {
            let place = |code| row.iter().position(|&c| c == code);
            if let (Some(a), Some(b)) = (place(left), place(right)) {
                let mut keys: Vec<usize> = (a.min(b) + 1..a.max(b)).collect();
                keys.sort_by_key(|i| (2 * i).abs_diff(a + b));
                return keys.into_iter().map(|i| row[i]).collect();
            }
        }
        vec![]
    }

    /// Gives the middle of the crossfader a key if it has none.
    fn find_middle(&mut self) {
        if self.code(Control::FaderMiddle).is_some() {
            return;
        }
        if let Some(code) = self.between().into_iter().find(|&c| self.control(c).is_none()) {
            self.0.insert(Control::FaderMiddle, code);
            return;
        }
        let euphoria = Control::Euphoria.default_code();
        if self.code(Control::Euphoria) == Some(Self::EUPHORIA_WITHOUT) && self.control(euphoria).is_none() {
            self.0.insert(Control::Euphoria, euphoria);
        }
        let near = [Control::FaderMiddle.default_code(), b'X', b'2', b'F', b'V'];
        let free = near.into_iter().chain(b'A'..=b'Z').find(|&c| self.control(c).is_none());
        if let Some(code) = free {
            self.0.insert(Control::FaderMiddle, code);
        }
    }

    /// A file that was edited by hand can have anything in it. What makes no sense goes back to its first key, or to
    /// none if that one is taken. One from before the middle of the crossfader had a key gets one.
    pub fn sane(mut self, style: FaderKeys) -> Self {
        let mut taken = vec![];
        self.0.retain(|_, code| {
            let fine = code::usable(*code) && !taken.contains(code);
            taken.push(*code);
            fine
        });
        if style == FaderKeys::Three {
            self.find_middle();
        }
        for c in Control::ALL.into_iter().filter(|c| c.used(style)) {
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
    pub(crate) fn find(&self, code: u8, hands: Hands, style: FaderKeys) -> Option<Key> {
        let game = self.control(code).filter(|c| c.used(style)).map(Control::key);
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
    /// A key for each position, where it stays. Files from before this was there have `tap` if nothing was chosen.
    #[default]
    #[serde(alias = "tap")]
    Three,
    /// One position further for each press, where it stays.
    Two,
    /// To one side while held, and back to the middle.
    Hold,
}

impl FaderKeys {
    pub const ALL: [Self; 3] = [Self::Three, Self::Two, Self::Hold];

    pub fn name(self) -> &'static str {
        match self {
            Self::Three => "3 keys",
            Self::Two => "2 keys",
            Self::Hold => "Hold",
        }
    }

    /// Where the fader goes from `at` when a key goes down. `side` is from [`Key::Fader`].
    pub fn press(self, at: f32, side: f32) -> f32 {
        match self {
            Self::Three => side,
            Self::Two | Self::Hold => (at + side).clamp(-1.0, 1.0),
        }
    }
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
        let map = map.sane(FaderKeys::Three);
        assert_eq!(map.code(Control::Green), Some(b'S'));
        assert_eq!(map.code(Control::Red), None, "its first key is taken");
        assert_eq!(map.code(Control::Blue), Some(b'D'));
        assert_eq!(map.code(Control::Pause), Some(b'P'));
        assert_eq!(map.code(Control::Euphoria), Some(code::SPACE));
        assert_eq!(map.code(Control::FaderMiddle), Some(b'W'));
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
        assert_eq!(map.find(0x25, Hands::Menu, FaderKeys::Three), button(Button::Left));
        assert_eq!(map.find(0x25, Hands::Keys, FaderKeys::Three), button(Button::Green));
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::Menu, FaderKeys::Three), None, "that is a click");
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::Keys, FaderKeys::Three), None);
        assert_eq!(map.find(code::LEFT_BUTTON, Hands::KeysAndMouse, FaderKeys::Three), button(Button::Blue));
        let blue = map.in_menus(Control::Blue).unwrap();
        assert_ne!(blue, b'D');
        assert!(map.watched().contains(&blue));
        assert_eq!(map.find(blue, Hands::Menu, FaderKeys::Three), button(Button::Blue));
        assert_eq!(map.find(blue, Hands::KeysAndMouse, FaderKeys::Three), None);
        assert_eq!(map.find(code::ESCAPE, Hands::Menu, FaderKeys::Three), button(Button::Back));
        assert_eq!(map.find(code::ESCAPE, Hands::Keys, FaderKeys::Three), button(Button::Start));
        map.put(Control::Pause, b'P');
        assert_eq!(
            map.find(code::ESCAPE, Hands::Keys, FaderKeys::Three),
            button(Button::Back),
            "still leaves the song"
        );
    }

    /// As it was saved before the middle of the crossfader had a key.
    fn old(change: impl Fn(&mut KeyMap)) -> KeyMap {
        let mut map = KeyMap::default();
        map.0.remove(&Control::FaderMiddle);
        map.put(Control::Euphoria, b'W');
        change(&mut map);
        map
    }

    #[test]
    fn older_files_get_a_key_for_the_middle() {
        assert_eq!(old(|_| {}).sane(FaderKeys::Three), KeyMap::default());
        assert_eq!(old(|_| {}).sane(FaderKeys::Hold), old(|_| {}), "nothing changes without it");
        // What the player chose stays, and the middle goes beside it.
        let chosen = old(|m| _ = m.put(Control::Green, code::SPACE));
        let map = chosen.clone().sane(FaderKeys::Three);
        assert_eq!(map.code(Control::FaderMiddle), Some(b'X'));
        assert!(chosen.0.iter().all(|(c, code)| map.code(*c) == Some(*code)));
    }

    #[test]
    fn the_middle_goes_between_the_other_two() {
        let middle = |left, right, taken: Option<u8>| {
            let map = old(|m| {
                m.put(Control::FaderLeft, left);
                m.put(Control::FaderRight, right);
                taken.into_iter().for_each(|code| _ = m.put(Control::Rewind, code));
            });
            let map = map.sane(FaderKeys::Three);
            (map.code(Control::FaderMiddle).unwrap(), map.code(Control::Euphoria).unwrap())
        };
        // Nothing has to make room there.
        assert_eq!(middle(b'J', b'L', None), (b'K', b'W'));
        assert_eq!(middle(b'1', b'5', None), (b'3', b'W'));
        assert_eq!(middle(b'1', b'5', Some(b'3')), (b'2', b'W'));
        assert_eq!(middle(0x25, 0x27, None), (0x28, b'W'));
        assert_eq!(middle(b'J', b'K', None), (b'W', code::SPACE), "no room between them");
    }

    #[test]
    fn going_through_the_styles_loses_no_keys() {
        for map in [
            KeyMap::default(),
            old(|m| _ = m.put(Control::Green, code::SPACE)).sane(FaderKeys::Three),
            old(|m| _ = m.put(Control::Euphoria, b'G')).sane(FaderKeys::Three),
        ] {
            let mut now = map.clone();
            for style in [FaderKeys::Two, FaderKeys::Hold, FaderKeys::Three] {
                now.restyle(style);
            }
            assert_eq!(now, map);
        }
        let mut map = KeyMap::default();
        map.restyle(FaderKeys::Two);
        assert_eq!(map, old(|_| {}), "all as it was");
    }

    #[test]
    fn a_middle_that_is_not_there_does_nothing() {
        let mut map = KeyMap::default();
        map.put(Control::Euphoria, b'G');
        map.restyle(FaderKeys::Two);
        assert_eq!(map.find(b'W', Hands::Keys, FaderKeys::Two), None);
        assert_eq!(map.find(b'W', Hands::Keys, FaderKeys::Three), Some(Key::Fader(0.0)));
    }
}
