//! The movement of the mouse as it reports it, without the acceleration of the pointer and without the edges of the
//! screen. The X server sends it to whoever asks, whichever window has the focus. With Wayland it comes with the events
//! of the window, see [`slid`].

use super::keys::press;
use crate::keyboard::code;
use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{ConnectionExt, Device, EventMask, Fp3232, XIEventMask};

/// Movement and wheel, in 256ths of a step and of a notch, because some mice report parts of them.
static MOVED: [AtomicI32; 3] = [const { AtomicI32::new(0) }; 3];
const PARTS: f32 = 256.0;

fn add(i: usize, v: f32) {
    MOVED[i].fetch_add((v * PARTS).round() as i32, Relaxed);
}

/// To the right and down, for windows without the X server.
pub fn slid(x: f32, y: f32) {
    add(0, x);
    add(1, y);
}

/// Notches of the wheel away from the player, for the same windows.
pub fn rolled(notches: f32) {
    add(2, notches);
}

pub struct Mouse {
    stop: Arc<AtomicBool>,
    /// What is left of the last step.
    part: [i32; 3],
}

impl Mouse {
    pub fn new() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let own = stop.clone();
        let thread = std::thread::Builder::new().name("input-mouse".into()).spawn(move || {
            if let Err(e) = listen(&own) {
                log::warn!("the X server does not tell the movement of the mouse: {e}");
            }
        });
        if let Err(e) = thread {
            log::error!("could not start the mouse thread: {e}");
        }
        Self { stop, part: [0; 3] }
    }

    /// Steps to the right and down, and notches of the wheel away from the player, since the last call.
    pub fn moved(&mut self) -> (i32, i32, i32) {
        let mut whole = [0; 3];
        for ((whole, part), new) in whole.iter_mut().zip(&mut self.part).zip(&MOVED) {
            *part += new.swap(0, Relaxed);
            *whole = *part / PARTS as i32;
            *part -= *whole * PARTS as i32;
        }
        whole.into()
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn listen(stop: &AtomicBool) -> Result<(), Box<dyn Error>> {
    if std::env::var_os("DISPLAY").is_none() {
        return Ok(());
    }
    djc_platform::boost_input_thread();
    let (server, screen) = x11rb::connect(None)?;
    server.xinput_xi_query_version(2, 2)?.reply()?;
    let mask = XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS | XIEventMask::RAW_BUTTON_RELEASE;
    let mask = EventMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] };
    server.xinput_xi_select_events(server.setup().roots[screen].root, &[mask])?.check()?;
    while !stop.load(Relaxed) {
        let Some(event) = server.poll_for_event()? else {
            std::thread::sleep(Duration::from_micros(500));
            continue;
        };
        match event {
            Event::XinputRawMotion(e) => {
                let [x, y] = travel(&e.valuator_mask, &e.axisvalues_raw);
                slid(x, y);
            }
            Event::XinputRawButtonPress(e) => button(e.detail, true),
            Event::XinputRawButtonRelease(e) => button(e.detail, false),
            _ => {}
        }
    }
    Ok(())
}

/// The first two axes. The mask tells which ones changed, and only those have a value.
fn travel(mask: &[u32], values: &[Fp3232]) -> [f32; 2] {
    let mut values = values.iter();
    let mut next = |axis: u32| {
        let there = mask.first().is_some_and(|m| m >> axis & 1 != 0);
        let v = if there { values.next() } else { None };
        v.map_or(0.0, |v| v.integral as f32 + v.frac as f32 / 4_294_967_296.0)
    };
    [next(0), next(1)]
}

fn button(number: u32, down: bool) {
    match number {
        1 => press(code::LEFT_BUTTON, down),
        2 => press(code::MIDDLE_BUTTON, down),
        3 => press(code::RIGHT_BUTTON, down),
        8 => press(code::SIDE_BACK, down),
        9 => press(code::SIDE_FORWARD, down),
        4 | 5 if down => rolled(if number == 4 { 1.0 } else { -1.0 }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_that_did_not_move_have_no_value() {
        let v = |integral, frac| Fp3232 { integral, frac };
        assert_eq!(travel(&[0b11], &[v(3, 0), v(-2, 1 << 31)]), [3.0, -1.5]);
        assert_eq!(travel(&[0b10], &[v(4, 0)]), [0.0, 4.0]);
        assert_eq!(travel(&[0b100], &[v(9, 0)]), [0.0, 0.0]);
        assert_eq!(travel(&[], &[]), [0.0, 0.0]);
    }
}
