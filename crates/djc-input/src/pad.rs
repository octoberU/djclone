use crate::RawPad;

/// What a controller for the Xbox 360 reports, in the terms of XInput.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    /// Goes up with every change.
    pub packet: u32,
    pub buttons: u16,
    /// Left, right.
    pub triggers: [u8; 2],
    /// Across, up.
    pub left: [i16; 2],
    pub right: [i16; 2],
}

/// How to read a controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Gamepad,
    Deck,
    Xbox360,
}

impl Profile {
    // Original controllers supply hardware IDs in the capabilities, not in live axis data.
    // https://github.com/TheNathannator/PlasticBand/blob/main/Docs/Instruments/Turntable/Xbox%20360.md
    pub fn of(vendor: u16, product: u16, gamepad: bool) -> Self {
        if vendor == 0x1430 && matches!(product, 0x1705 | 0x1715) {
            Self::Xbox360
        } else if gamepad {
            Self::Gamepad
        } else {
            // Santroller can also use subtype 0x17. Keep its original fader polarity.
            Self::Deck
        }
    }

    pub fn report(self, p: Pad) -> RawPad {
        let mut raw = RawPad { packet: p.packet, buttons: p.buttons, ..Default::default() };
        if self == Self::Gamepad {
            // Stick drift must never count as a scratch or letter jump.
            return raw;
        }
        raw.platter = if p.left[0] != 0 { p.left[0] } else { p.left[1] };
        [raw.effects, raw.fader] = p.right;
        if self == Self::Xbox360 {
            // Lane buttons are also mirrored on A/B/X. Merge without double presses.
            let lanes = (p.triggers[0] | p.triggers[1]) & 7;
            raw.buttons |= u16::from(lanes) << 12;
            raw.fader = raw.fader.saturating_neg();
        }
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, Calibration, Decoder, Kind, Source};
    use djc_core::FaderPos;

    #[test]
    fn xbox360_replays_both_platter_mounts_through_the_decoder() {
        for (product, right) in [(0x1705, true), (0x1715, false)] {
            let profile = Profile::of(0x1430, product, false);
            assert_eq!(profile, Profile::Xbox360);
            let mut d = Decoder::new(Source::Pad(3));
            let cal = Calibration::default();
            let mut s = Pad::default();
            d.sample(profile.report(s), 0.0, &cal, |_| {});
            s.packet = 42;
            s.buttons = 0xf019;
            if right {
                s.left[1] = -1;
                s.triggers[1] = 7;
            } else {
                s.left[0] = -1;
                s.triggers[0] = 7;
            }
            s.right[0] = 32000;
            s.right[1] = i16::MAX;
            let mut events = vec![];
            d.sample(profile.report(s), 0.01, &cal, |e| {
                assert_eq!(e.source, Source::Pad(3));
                events.push(e.kind);
            });
            assert_eq!(d.raw().unwrap().packet, 42);
            for button in
                [Button::Green, Button::Red, Button::Blue, Button::Euphoria, Button::Start, Button::Up, Button::Right]
            {
                assert_eq!(events.iter().filter(|&&k| k == Kind::Button { button, down: true }).count(), 1);
            }
            assert_eq!(d.zone(), FaderPos::Left);
            assert!(events.contains(&Kind::Platter { raw: -1, dt: 0.0 }));
            assert!(events.contains(&Kind::Effects(32000.0 / 32768.0)));
            events.clear();
            s.buttons = 0x20;
            s.right[0] = -32000;
            s.right[1] = i16::MIN;
            if right {
                s.left[1] = 64;
            } else {
                s.left[0] = 64;
            }
            d.sample(profile.report(s), 0.02, &cal, |e| events.push(e.kind));
            assert!(events.contains(&Kind::Button { button: Button::Select, down: true }));
            assert!(events.contains(&Kind::Effects(-32000.0 / 32768.0)));
            assert!(events.contains(&Kind::Platter { raw: 64, dt: 0.01 }));
            assert_eq!(d.zone(), FaderPos::Right);
            assert!(!events.contains(&Kind::Button { button: Button::Green, down: false }));
            events.clear();
            d.disconnect(0.03, |e| events.push(e.kind));
            assert!(events.contains(&Kind::Button { button: Button::Green, down: false }));
            assert!(events.contains(&Kind::Platter { raw: 0, dt: 0.0 }));
            d.sample(profile.report(s), 0.04, &cal, |e| assert!(!matches!(e.kind, Kind::Button { down: true, .. })));
        }
    }

    #[test]
    fn xbox_profile_does_not_change_santroller_or_enable_gamepad_drift() {
        let s = Pad { packet: 0, buttons: 0x8000, triggers: [255, 0], left: [1, -1], right: [3000, 31000] };
        let pad = Profile::of(0, 0, true);
        assert_eq!(pad.report(s), RawPad { buttons: 0x8000, ..Default::default() });
        let generic = Profile::of(0x1430, 0, false);
        assert_eq!(generic.report(s), RawPad { buttons: 0x8000, platter: 1, fader: 31000, effects: 3000, packet: 0 });
    }
}
