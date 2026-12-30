//! Controllers through the kernel's input events, the PS3 mode through HID, and the keyboard through X11.

mod deck;
mod evdev;
mod keys;
mod pads;

pub use deck::Deck;
pub use keys::{Keys, forget_keys, typed};
pub use pads::Pads;
