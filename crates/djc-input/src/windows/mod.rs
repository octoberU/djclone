//! XInput, WinUSB and HID.

mod deck;

pub use deck::Deck;

use crate::pad::{Pad, Profile};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::Input::XboxController::{
    XINPUT_CAPABILITIES, XINPUT_DEVSUBTYPE_GAMEPAD, XINPUT_FLAG, XINPUT_STATE, XInputGetCapabilities, XInputGetState,
};

/// The controllers for the Xbox 360, by XInput slot.
pub struct Pads;

impl Pads {
    pub fn new() -> Self {
        Self
    }

    /// What is in a slot that was empty. Can take milliseconds if it still is.
    pub fn find(&self, slot: usize) -> Option<Profile> {
        read_pad(slot)?;
        let mut caps = XINPUT_CAPABILITIES::default();
        if unsafe { XInputGetCapabilities(slot as u32, XINPUT_FLAG(0), &mut caps) } != 0 {
            // Retry on the next scan. Never interpret an unclassified stick as a platter.
            return None;
        }
        let profile = profile(&caps);
        log::info!("XInput slot {} subtype {:#x} uses {profile:?}", slot + 1, caps.SubType.0);
        Some(profile)
    }

    /// `None` when it was unplugged. `profile` is what is known about it so far.
    pub fn read(&self, slot: usize, profile: Profile) -> Option<(Profile, Pad)> {
        read_pad(slot).map(|state| (profile, pad(state)))
    }
}

fn read_pad(slot: usize) -> Option<XINPUT_STATE> {
    let mut s = XINPUT_STATE::default();
    (unsafe { XInputGetState(slot as u32, &mut s) } == 0).then_some(s)
}

fn profile(c: &XINPUT_CAPABILITIES) -> Profile {
    Profile::of(c.Gamepad.sThumbLX as u16, c.Gamepad.sThumbLY as u16, c.SubType == XINPUT_DEVSUBTYPE_GAMEPAD)
}

fn pad(state: XINPUT_STATE) -> Pad {
    let p = state.Gamepad;
    Pad {
        packet: state.dwPacketNumber,
        buttons: p.wButtons.0,
        triggers: [p.bLeftTrigger, p.bRightTrigger],
        left: [p.sThumbLX, p.sThumbLY],
        right: [p.sThumbRX, p.sThumbRY],
    }
}

/// The keyboard, whichever window has the focus.
pub struct Keys;

impl Keys {
    pub fn new() -> Self {
        Self
    }

    /// Goes before `down` in every round.
    pub fn refresh(&mut self) {}

    pub fn down(&self, code: u8) -> bool {
        unsafe { GetAsyncKeyState(code as i32) < 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::XboxController::{XINPUT_DEVSUBTYPE, XINPUT_GAMEPAD, XINPUT_GAMEPAD_BUTTON_FLAGS};

    #[test]
    fn controllers_are_told_apart_by_their_capabilities() {
        let caps = |kind, vendor, product| XINPUT_CAPABILITIES {
            SubType: XINPUT_DEVSUBTYPE(kind),
            Gamepad: XINPUT_GAMEPAD { sThumbLX: vendor, sThumbLY: product, ..Default::default() },
            ..Default::default()
        };
        assert_eq!(profile(&caps(0x17, 0x1430, 0x1705)), Profile::Xbox360);
        assert_eq!(profile(&caps(0x17, 0x1430, 0)), Profile::Deck);
        assert_eq!(profile(&caps(1, 0, 0)), Profile::Gamepad);
    }

    #[test]
    fn every_field_of_a_controller_arrives() {
        let state = XINPUT_STATE {
            dwPacketNumber: 1,
            Gamepad: XINPUT_GAMEPAD {
                wButtons: XINPUT_GAMEPAD_BUTTON_FLAGS(2),
                bLeftTrigger: 3,
                bRightTrigger: 4,
                sThumbLX: 5,
                sThumbLY: 6,
                sThumbRX: 7,
                sThumbRY: 8,
            },
        };
        assert_eq!(pad(state), Pad { packet: 1, buttons: 2, triggers: [3, 4], left: [5, 6], right: [7, 8] });
    }
}
