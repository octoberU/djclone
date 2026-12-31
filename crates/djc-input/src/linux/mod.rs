//! Controllers through the kernel's input events, the PS3 mode through HID, and the keyboard and
//! the mouse through X11.

mod deck;
mod evdev;
mod keys;
mod mouse;
mod pads;

pub use deck::Deck;
pub use keys::{Keys, at, european, forget_keys, letter, press, typed};
pub use mouse::{Mouse, rolled, slid};
pub use pads::Pads;
