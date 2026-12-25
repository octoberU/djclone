use crate::Button;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Button(Button),
    /// Platter speed while held.
    Platter(i32),
    /// Moves the fader one position to that side, where it stays.
    Fader(f32),
    /// Turns the effects dial.
    Effects(f32),
}

/// Windows virtual-key codes and what they do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyMap(pub Vec<(u8, Key)>);

impl Default for KeyMap {
    fn default() -> Self {
        use Button::*;
        Self(vec![
            (b'A', Key::Button(Green)),
            (b'S', Key::Button(Red)),
            (b'D', Key::Button(Blue)),
            (b'J', Key::Platter(-6)),
            (b'K', Key::Platter(6)),
            (b'Q', Key::Fader(-1.0)),
            (b'E', Key::Fader(1.0)),
            (b'U', Key::Effects(-1.0)),
            (b'I', Key::Effects(1.0)),
            (0x20, Key::Button(Euphoria)),
            (b'R', Key::Button(Rewind)),
            (0x26, Key::Button(Up)),
            (0x28, Key::Button(Down)),
            (0x25, Key::Button(Left)),
            (0x27, Key::Button(Right)),
            (0x0D, Key::Button(Confirm)),
            (0x1B, Key::Button(Back)),
            (0x09, Key::Button(Select)),
        ])
    }
}
