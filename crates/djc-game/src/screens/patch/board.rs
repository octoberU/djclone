//! Where every key is on the picture of the keyboard.

use djc_input::{InputConfig, code};
use djc_ui::{Rect, Vec2, vec2};

/// Size of a key, and the top left corner of the keyboard.
pub const UNIT: f32 = 66.0;
pub const PLACE: Vec2 = vec2(114.0, 670.0);
pub const SIZE: Vec2 = vec2(16.0 * UNIT, 6.0 * UNIT);
/// Keys that the picture does not have, such as those with numbers on the right, lie beside it.
const LOOSE: Vec2 = vec2(PLACE.x + SIZE.x + 34.0, PLACE.y);

/// Code on an American keyboard and width of the keys from left to right. 0 is a gap, and 1 a key that nothing can be put on, whose code is 0
/// from there on.
const ROWS: [&[(u8, f32)]; 6] = [
    &[
        (0x1b, 1.0),
        (0, 0.5),
        (0x70, 1.0),
        (0x71, 1.0),
        (0x72, 1.0),
        (0x73, 1.0),
        (0x74, 1.0),
        (0x75, 1.0),
        (0x76, 1.0),
        (0x77, 1.0),
        (0x78, 1.0),
        (0x79, 1.0),
        (0x7a, 1.0),
        (0x7b, 1.0),
        (0, 0.5),
        (0x2d, 1.0),
        (0x2e, 1.0),
    ],
    &[
        (0xc0, 1.0),
        (b'1', 1.0),
        (b'2', 1.0),
        (b'3', 1.0),
        (b'4', 1.0),
        (b'5', 1.0),
        (b'6', 1.0),
        (b'7', 1.0),
        (b'8', 1.0),
        (b'9', 1.0),
        (b'0', 1.0),
        (0xbd, 1.0),
        (0xbb, 1.0),
        (0x08, 2.0),
        (0x24, 1.0),
    ],
    &[
        (0x09, 1.5),
        (b'Q', 1.0),
        (b'W', 1.0),
        (b'E', 1.0),
        (b'R', 1.0),
        (b'T', 1.0),
        (b'Y', 1.0),
        (b'U', 1.0),
        (b'I', 1.0),
        (b'O', 1.0),
        (b'P', 1.0),
        (0xdb, 1.0),
        (0xdd, 1.0),
        (0xdc, 1.5),
        (0x23, 1.0),
    ],
    &[
        (0x14, 1.75),
        (b'A', 1.0),
        (b'S', 1.0),
        (b'D', 1.0),
        (b'F', 1.0),
        (b'G', 1.0),
        (b'H', 1.0),
        (b'J', 1.0),
        (b'K', 1.0),
        (b'L', 1.0),
        (0xba, 1.0),
        (0xde, 1.0),
        (0x0d, 2.25),
        (0x21, 1.0),
    ],
    &[
        (0xa0, 2.25),
        (b'Z', 1.0),
        (b'X', 1.0),
        (b'C', 1.0),
        (b'V', 1.0),
        (b'B', 1.0),
        (b'N', 1.0),
        (b'M', 1.0),
        (0xbc, 1.0),
        (0xbe, 1.0),
        (0xbf, 1.0),
        (0xa1, 1.75),
        (0x26, 1.0),
        (0x22, 1.0),
    ],
    &[
        (0xa2, 1.25),
        (1, 1.25),
        (0xa4, 1.25),
        (0x20, 6.25),
        (0xa5, 1.0),
        (1, 1.0),
        (0xa3, 1.0),
        (0x25, 1.0),
        (0x28, 1.0),
        (0x27, 1.0),
    ],
];

/// The keys of the picture, as on the player's own keyboard, and then the others that are in use.
pub fn keys(config: &InputConfig) -> Vec<(u8, Rect)> {
    let mut all = vec![];
    let european = code::european();
    let mut add = |code: u8, x: f32, y: usize, w: f32, h: f32| {
        let r = Rect::new(PLACE.x + x * UNIT, PLACE.y + y as f32 * UNIT, w * UNIT, h * UNIT);
        all.push((if code > 1 { code::at(code) } else { 0 }, r));
    };
    for (y, row) in ROWS.iter().enumerate() {
        let mut x = 0.0;
        for &(code, w) in *row {
            match code {
                0 => {}
                0xa0 if european => {
                    add(code, x, y, w - 1.0, 1.0);
                    add(0xe2, x + w - 1.0, y, 1.0, 1.0);
                }
                // Enter takes this place, and the key is beside it.
                0xdc if european => {}
                0x0d if european => {
                    add(0xdc, x, y, 1.0, 1.0);
                    add(code, x + 1.0, y - 1, w - 1.0, 2.0);
                }
                _ => add(code, x, y, w, 1.0),
            }
            x += w;
        }
    }
    let mut free = 0;
    for control in djc_input::Control::ALL {
        if let Some(code) = config.code(control).filter(|&c| !code::mouse(c) && all.iter().all(|k| k.0 != c)) {
            let (column, row) = (free / 6, free % 6);
            let at = LOOSE + vec2(column as f32 * (UNIT + 4.0), row as f32 * UNIT);
            all.push((code, Rect::new(at.x, at.y, UNIT, UNIT)));
            free += 1;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_input::Control;

    #[test]
    fn every_key_is_there_once_and_the_rows_are_full() {
        let mut config = InputConfig::default();
        config.bindings.put(Control::Green, 0x65);
        let all = keys(&config);
        for (i, k) in all.iter().enumerate().filter(|k| k.1.0 != 0) {
            assert!(code::usable(k.0), "{:x}", k.0);
            assert!(all[..i].iter().all(|o| o.0 != k.0), "{:x}", k.0);
        }
        for row in ROWS {
            assert_eq!(row.iter().map(|k| k.1).sum::<f32>(), 16.0);
        }
        assert_eq!(all.last().unwrap().0, 0x65);
        // Everything else that could be chosen is only on a number pad, on other keyboards, or on the mouse.
        let missing = code::all().filter(|c| !code::mouse(*c) && all.iter().all(|k| k.0 != *c));
        assert!(missing.into_iter().all(|c| (0x60..=0x6f).contains(&c) || matches!(c, 0xdf | 0xe2 | 0xdc)));
    }
}
