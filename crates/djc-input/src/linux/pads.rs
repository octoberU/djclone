use super::evdev::*;
use crate::pad::{Pad, Profile};
use std::sync::Mutex;

/// The controllers, by slot. Slots are filled from the first one on.
pub struct Pads([Mutex<Option<Open>>; 4]);

struct Open {
    name: String,
    device: Device,
    /// Triangle and square are where Y and X are on an Xbox controller, so the kernel's names for them are swapped.
    playstation: bool,
    /// Behind a wireless receiver, a deck looks like every other controller.
    unsure: bool,
}

impl Pads {
    pub fn new() -> Self {
        Self([const { Mutex::new(None) }; 4])
    }

    /// What is in a slot that was empty.
    pub fn find(&self, slot: usize) -> Option<Profile> {
        let open: Vec<_> = self.0.iter().map(|s| s.lock().unwrap().as_ref().map(|o| o.name.clone())).collect();
        if open[..slot].iter().any(|o| o.is_none()) {
            // It would have been there.
            return None;
        }
        let all: Vec<_> = devices().into_iter().filter(is_pad).collect();
        // Steam adds a copy of every controller. It counts if the original is hidden.
        let original = |f: &Found| (f.vendor, f.product) != (0x28de, 0x11ff);
        let copies = !all.iter().any(original);
        for found in all.iter().filter(|f| copies || original(f)) {
            if open.iter().flatten().any(|o| *o == found.name) {
                continue;
            }
            let (profile, unsure) = profile(found);
            let Ok(device) = Device::open(&found.name, unsure || profile != Profile::Gamepad) else { continue };
            log::info!(
                "{} {:04x}:{:04x} is controller {}, and uses {profile:?}",
                found.name,
                found.vendor,
                found.product,
                slot + 1
            );
            // Sony and Nintendo.
            let playstation = matches!(found.vendor, 0x054c | 0x057e);
            *self.0[slot].lock().unwrap() = Some(Open { name: found.name.clone(), device, playstation, unsure });
            return Some(profile);
        }
        None
    }

    /// `None` when it was unplugged. `profile` is what is known about it so far.
    pub fn read(&self, slot: usize, profile: Profile) -> Option<(Profile, Pad)> {
        let mut place = self.0[slot].lock().unwrap();
        let open = place.as_mut()?;
        if let Err(e) = open.device.update() {
            log::info!("controller {} is gone: {e}", slot + 1);
            *place = None;
            return None;
        }
        let pad = pad(&open.device, open.playstation);
        if open.unsure && profile == Profile::Gamepad && platter_button(&pad) {
            log::info!("controller {} is a turntable", slot + 1);
            return Some((Profile::Xbox360, pad));
        }
        Some((profile, pad))
    }
}

/// Anything with the buttons of a gamepad, except for the deck in PS3 mode.
fn is_pad(found: &Found) -> bool {
    found.has_key(BTN_SOUTH) && (found.vendor, found.product) != super::deck::TURNTABLE
}

/// How to read a controller, and whether it could still turn out to be a deck.
fn profile(found: &Found) -> (Profile, bool) {
    let (vendor, product) = (found.vendor, found.product);
    // The wireless receivers, and what is connected to them on newer kernels.
    let wireless = vendor == 0x045e && matches!(product, 0x0291 | 0x02a1 | 0x02a9 | 0x0719);
    // Santroller has the kind of device in its version.
    // https://github.com/TheNathannator/PlasticBand/blob/main/Docs/Other/Santroller.md
    let santroller = (vendor, product, found.version >> 8) == (0x1209, 0x2882, 0x08);
    (Profile::of(vendor, product, !santroller), wireless)
}

/// Only the deck sends the color of a platter button both as a small number in a trigger and as a normal button.
fn platter_button(p: &Pad) -> bool {
    let lanes = match p.triggers {
        [0, n @ 1..=7] | [n @ 1..=7, 0] => n,
        _ => return false,
    };
    // A stick is hardly ever this close to its center, but the platter stands still when it is not turned.
    p.buttons >> 12 & 7 == u16::from(lanes) && p.left.iter().all(|v| v.abs() <= 64)
}

fn pad(d: &Device, playstation: bool) -> Pad {
    let (x, y) = if playstation { (BTN_WEST, BTN_NORTH) } else { (BTN_NORTH, BTN_WEST) };
    let across = d.abs(ABS_HAT0X);
    let down = d.abs(ABS_HAT0Y);
    let buttons = [
        (0x0001, down < 0 || d.key(BTN_DPAD_UP)),
        (0x0002, down > 0 || d.key(BTN_DPAD_UP + 1)),
        (0x0004, across < 0 || d.key(BTN_DPAD_UP + 2)),
        (0x0008, across > 0 || d.key(BTN_DPAD_UP + 3)),
        (0x0010, d.key(BTN_START)),
        (0x0020, d.key(BTN_SELECT)),
        (0x0040, d.key(BTN_THUMBL)),
        (0x0080, d.key(BTN_THUMBR)),
        (0x0100, d.key(BTN_TL)),
        (0x0200, d.key(BTN_TR)),
        (0x1000, d.key(BTN_SOUTH)),
        (0x2000, d.key(BTN_EAST)),
        (0x4000, d.key(x)),
        (0x8000, d.key(y)),
    ];
    let number = |code| d.abs(code).clamp(i16::MIN.into(), i16::MAX.into()) as i16;
    Pad {
        packet: d.reports,
        buttons: buttons.iter().filter(|b| b.1).fold(0, |all, b| all | b.0),
        triggers: [ABS_Z, ABS_RZ].map(|code| d.abs(code).clamp(0, 255) as u8),
        // The driver turns these around with `~`, so that up is negative.
        left: [number(ABS_X), !number(ABS_Y)],
        right: [number(ABS_RX), !number(ABS_RY)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wireless_deck_is_known_by_its_first_platter_button() {
        let deck = Pad { buttons: 0x3000, triggers: [0, 3], left: [0, -5], right: [900, 12], packet: 1 };
        assert!(platter_button(&deck));
        for other in [
            // The same button on the right of the deck has no trigger.
            Pad { triggers: [0, 0], ..deck },
            // A trigger that is pulled with a button held.
            Pad { triggers: [0, 200], ..deck },
            Pad { buttons: 0x1000, ..deck },
            Pad { left: [900, 40], ..deck },
        ] {
            assert!(!platter_button(&other), "{other:?}");
        }
    }
}
