//! Turntable, keyboard and mouse, read on their own threads and timestamped there.

mod decode;
mod hand;
mod keyboard;
mod pad;
mod ps3;
mod rub;
mod system;

/// How this system reads devices: `Pads` for controllers of the Xbox 360, `Deck` for the PS3 mode, `Keys` and
/// `Mouse`.
#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
mod devices;

#[cfg(target_os = "linux")]
pub use devices::{forget_keys, press, rolled, slid, typed};

pub use decode::{Calibration, Decoder, RawPad};
pub use hand::Hand;
pub use keyboard::{Control, FaderKeys, Forward, Hands, Key, KeyMap, Mouse, code};
pub use rub::Lean;
pub use system::{InputConfig, InputSystem, PS3_SLOT, Snapshot};

use djc_core::FaderPos;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Green,
    Red,
    Blue,
    Euphoria,
    Start,
    Select,
    Up,
    Down,
    Left,
    Right,
    /// This and the next two are only on the keyboard.
    Confirm,
    Back,
    Rewind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// XInput slot, or `PS3_SLOT`.
    Pad(u8),
    /// Also the mouse.
    Keyboard,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Button {
        button: Button,
        down: bool,
    },
    /// Platter speed in raw units, and the seconds since the last event if it was turning. 0 means it stopped.
    Platter {
        raw: i32,
        dt: f32,
    },
    /// Crossfader from -1 (left) to 1 (right).
    Fader {
        position: f32,
        /// Calibrated movement since the last report. Zero on connection.
        delta: f32,
        zone: FaderPos,
    },
    /// Effects dial from -1 to 1.
    Effects(f32),
    Connected(bool),
    /// Any key, by its [`code`], and the movement of the mouse in its own steps. Only with [`Hands::Binding`].
    Key {
        code: u8,
        down: bool,
    },
    Mouse {
        x: f32,
        y: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// From `djc_platform::host_time`, the same clock as the audio.
    pub time: f64,
    pub source: Source,
    pub kind: Kind,
}
