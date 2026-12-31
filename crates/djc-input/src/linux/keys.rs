//! The keyboard. The X server is asked for it a thousand times a second, like Windows on Windows. Its events would
//! only arrive with the next picture. With Wayland there are only events, see [`typed`].

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

/// One bit per Windows virtual-key code, which is how the settings name keys.
#[derive(Default)]
struct Table([AtomicU64; 4]);

impl Table {
    const fn new() -> Self {
        Self([const { AtomicU64::new(0) }; 4])
    }

    fn set(&self, code: u8, down: bool) {
        let (word, bit) = (&self.0[code as usize / 64], 1 << (code % 64));
        _ = if down { word.fetch_or(bit, Relaxed) } else { word.fetch_and(!bit, Relaxed) };
    }

    fn get(&self, code: u8) -> bool {
        self.0[code as usize / 64].load(Relaxed) >> (code % 64) & 1 != 0
    }
}

static TYPED: Table = Table::new();

/// A button of the mouse, by its virtual-key code.
pub fn press(code: u8, down: bool) {
    TYPED.set(code, down);
}

/// The sign on a key of an American keyboard.
pub fn letter(code: u8) -> Option<char> {
    const SIGNS: [(u8, &str); 2] = [(0xba, ";=,-./`"), (0xdb, "[\\]'")];
    let sign = |(first, signs): (u8, &str)| signs.chars().nth(code.checked_sub(first)? as usize);
    SIGNS.into_iter().find_map(sign).or((code == 0xe2).then_some('<'))
}

/// See [`crate::code::at`]. Apart from letters, codes are places here, see [`Layout`].
pub fn at(code: u8) -> u8 {
    code
}

pub fn european() -> bool {
    false
}

/// For windows without the X server: a key by its number in the kernel, and the letter on it in the player's layout.
pub fn typed(key: u32, letter: Option<char>, down: bool) {
    match letter.map(|c| c.to_ascii_uppercase()) {
        Some(c) if c.is_ascii_alphanumeric() => TYPED.set(c as u8, down),
        // As on Windows, other alphabets have the letters of an American keyboard, and digits do not need shift.
        letter => {
            let foreign = letter.is_some_and(|c| !c.is_ascii());
            for code in (1..=255u8).filter(|c| foreign || !c.is_ascii_uppercase()) {
                if places(code).contains(&(key as u16)) {
                    TYPED.set(code, down);
                }
            }
        }
    }
}

/// When the window loses the focus, since nobody tells it about keys that are released then.
pub fn forget_keys() {
    TYPED.0.iter().for_each(|w| w.store(0, Relaxed));
}

struct Shared {
    down: Table,
    /// Somebody wants to know.
    asked: AtomicBool,
    stop: AtomicBool,
}

pub struct Keys(Arc<Shared>);

impl Keys {
    pub fn new() -> Self {
        let shared = Arc::new(Shared { down: Table::new(), asked: false.into(), stop: false.into() });
        let own = shared.clone();
        // On its own thread, so that a busy X server does not hold up the turntable.
        let thread = std::thread::Builder::new().name("input-keys".into()).spawn(move || {
            if let Err(e) = watch(&own) {
                log::warn!("no keyboard from the X server: {e}");
                own.down.0.iter().for_each(|w| w.store(0, Relaxed));
            }
        });
        if let Err(e) = thread {
            log::error!("could not start the keyboard thread: {e}");
        }
        Self(shared)
    }

    /// Goes before `down` in every round.
    pub fn refresh(&mut self) {
        self.0.asked.store(true, Relaxed);
    }

    pub fn down(&self, code: u8) -> bool {
        self.0.down.get(code) || TYPED.get(code)
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
    }
}

fn watch(shared: &Shared) -> Result<(), Box<dyn Error>> {
    if std::env::var_os("DISPLAY").is_none() {
        return Ok(());
    }
    djc_platform::boost_input_thread();
    let timer = djc_platform::PreciseTimer::new();
    let (server, _) = x11rb::connect(None)?;
    let mut layout = Layout::new(&server)?;
    // Rounds since somebody asked. Without the focus, nobody does.
    let mut quiet = 100;
    while !shared.stop.load(Relaxed) {
        quiet = if shared.asked.swap(false, Relaxed) { 0 } else { quiet + 1 };
        if quiet > 100 {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let begun = djc_platform::host_time();
        let keys = server.query_keymap()?.reply()?.keys;
        for (word, new) in shared.down.0.iter().zip(layout.down(&keys)) {
            word.store(new, Relaxed);
        }
        while let Some(event) = server.poll_for_event()? {
            if let Event::MappingNotify(_) = event {
                layout = Layout::new(&server)?;
            }
        }
        timer.sleep(0.001 - (djc_platform::host_time() - begun));
    }
    Ok(())
}

/// The keys of the X server for every code.
struct Layout(Vec<(u8, u8)>);

impl Layout {
    fn new(server: &RustConnection) -> Result<Self, Box<dyn Error>> {
        let (min, max) = (server.setup().min_keycode, server.setup().max_keycode);
        let map = server.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        Ok(Self::of(min, map.keysyms_per_keycode as usize, &map.keysyms))
    }

    /// `signs` has `per_key` entries for each key: without and with shift, and the same for a second layout.
    fn of(min: u8, per_key: usize, signs: &[u32]) -> Self {
        let find = |sign: u32, column: usize| {
            let mut keys = signs.chunks_exact(per_key.max(1));
            let at = keys.position(|k| k.get(column) == Some(&sign))?;
            Some(min + at as u8)
        };
        let mut all = vec![];
        for code in 1..=255u8 {
            // Letters and digits are where the player's layout has them, and everything else where it always is.
            let sign = code.to_ascii_lowercase() as u32;
            let own = code.is_ascii_digit() || code.is_ascii_uppercase();
            match own.then(|| find(sign, 0).or_else(|| find(sign, 2))).flatten() {
                Some(key) => all.push((code, key)),
                // The X server counts from 8.
                None => all.extend(places(code).iter().filter(|p| **p != 0).map(|p| (code, *p as u8 + 8))),
            }
        }
        Self(all)
    }

    fn down(&self, keys: &[u8; 32]) -> [u64; 4] {
        let mut out = [0; 4];
        for (code, key) in &self.0 {
            if keys[*key as usize / 8] >> (key % 8) & 1 != 0 {
                out[*code as usize / 64] |= 1 << (code % 64);
            }
        }
        out
    }
}

/// Where a virtual key of Windows is on an American keyboard, as the kernel numbers the keys. 0 for none.
fn places(code: u8) -> [u16; 2] {
    let row = |keys: &[u8], first: u16| keys.iter().position(|k| *k == code).map(|i| [first + i as u16, 0]);
    let letters = [(&b"1234567890"[..], 2), (b"QWERTYUIOP", 16), (b"ASDFGHJKL", 30), (b"ZXCVBNM", 44)];
    if let Some(place) = letters.iter().find_map(|(keys, first)| row(keys, *first)) {
        return place;
    }
    match code {
        0x08 => [14, 0],
        0x09 => [15, 0],
        // Also on the number pad.
        0x0d => [28, 96],
        // Shift, control and alt on both sides.
        0x10 => [42, 54],
        0x11 => [29, 97],
        0x12 => [56, 100],
        0x14 => [58, 0],
        0x1b => [1, 0],
        0x20 => [57, 0],
        // Page up and down, end, home, the arrows, insert, delete.
        0x21..=0x28 => [[104, 109, 107, 102, 105, 103, 106, 108][code as usize - 0x21], 0],
        0x2d => [110, 0],
        0x2e => [111, 0],
        // The number pad.
        0x60..=0x69 => [[82, 79, 80, 81, 75, 76, 77, 71, 72, 73][code as usize - 0x60], 0],
        0x6a => [55, 0],
        0x6b => [78, 0],
        0x6d => [74, 0],
        0x6e => [83, 0],
        0x6f => [98, 0],
        // F1 to F12.
        0x70..=0x79 => [59 + code as u16 - 0x70, 0],
        0x7a => [87, 0],
        0x7b => [88, 0],
        // Shift, control and alt on one side.
        0xa0..=0xa5 => [[42, 54, 29, 97, 56, 100][code as usize - 0xa0], 0],
        // Punctuation: ; = , - . / ` [ \ ] '
        0xba..=0xc0 => [[39, 13, 51, 12, 52, 53, 41][code as usize - 0xba], 0],
        0xdb..=0xde => [[26, 43, 27, 40][code as usize - 0xdb], 0],
        0xe2 => [86, 0],
        _ => [0, 0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses keys by their numbers in the kernel, with this on them.
    fn down(layout: &Layout, keys: &[u16]) -> Vec<u8> {
        let mut state = [0; 32];
        for key in keys {
            state[(key + 8) as usize / 8] |= 1 << ((key + 8) % 8);
        }
        let table = layout.down(&state);
        (1..=255).filter(|c| table[*c as usize / 64] >> (c % 64) & 1 != 0).collect()
    }

    fn layout(rows: &[(u16, &str)]) -> Layout {
        let mut signs = vec![0; 248 * 2];
        for (first, text) in rows {
            for (i, c) in text.chars().enumerate() {
                signs[(*first as usize + i) * 2] = c as u32;
            }
        }
        Layout::of(8, 2, &signs)
    }

    #[test]
    fn letters_follow_the_layout() {
        let french = layout(&[(2, "&é\"'(-è_çà"), (16, "azertyuiop"), (30, "qsdfghjklm"), (44, "wxcvbn")]);
        assert_eq!(down(&french, &[16]), b"A");
        assert_eq!(down(&french, &[30, 31]), b"QS");
        assert_eq!(down(&french, &[2]), b"1");
        let russian = layout(&[(16, "йцукенгшщз"), (30, "фывапролд")]);
        assert_eq!(down(&russian, &[30, 16]), b"AQ");
    }

    #[test]
    fn other_keys_stay_in_their_place() {
        let plain = layout(&[]);
        assert_eq!(down(&plain, &[28]), [0x0d]);
        assert_eq!(down(&plain, &[96]), [0x0d]);
        assert_eq!(down(&plain, &[103, 105, 106, 108]), [0x25, 0x26, 0x27, 0x28]);
        assert_eq!(down(&plain, &[42]), [0x10, 0xa0]);
        assert_eq!(down(&plain, &[1, 15, 57]), [0x09, 0x1b, 0x20]);
    }

    #[test]
    fn every_key_that_can_be_chosen_has_a_place() {
        for code in crate::code::all().filter(|c| !crate::code::mouse(*c)) {
            assert_ne!(places(code)[0], 0, "{code:#x}");
            assert_ne!(crate::code::name(code), "?", "{code:#x}");
        }
    }

    #[test]
    fn keys_from_events_follow_the_layout_too() {
        let held = || (1..=255).filter(|c| TYPED.get(*c)).collect::<Vec<u8>>();
        // A on a French keyboard, the digit 1 on it, and the key for A on a Russian one.
        typed(16, Some('a'), true);
        assert_eq!(held(), b"A");
        typed(2, Some('&'), true);
        assert_eq!(held(), b"1A");
        typed(16, Some('a'), false);
        typed(30, Some('ф'), true);
        assert_eq!(held(), b"1A");
        // An apostrophe where Q was, with Dvorak.
        typed(16, Some('\''), true);
        assert_eq!(held(), b"1A");
        typed(28, None, true);
        assert_eq!(held(), b"\r1A");
        forget_keys();
        assert_eq!(held(), b"");
    }
}
