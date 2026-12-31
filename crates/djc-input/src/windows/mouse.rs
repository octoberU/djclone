//! The movement of the mouse as it reports it, without the acceleration of the pointer and without the edges of the
//! screen.

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIM_TYPEMOUSE,
    RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostThreadMessageW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_INPUT, WM_QUIT,
};
use windows::core::w;

/// Bits of `usFlags` and `usButtonFlags`.
const ABSOLUTE: u16 = 1;
const WHEEL: u16 = 0x0400;
/// A notch of the wheel.
const NOTCH: i32 = 120;

#[derive(Default)]
struct Shared {
    x: AtomicI32,
    y: AtomicI32,
    wheel: AtomicI32,
    /// To stop it.
    thread: AtomicU32,
}

pub struct Mouse {
    shared: Arc<Shared>,
    /// Part of a notch, from wheels without notches.
    part: i32,
    thread: Option<JoinHandle<()>>,
}

impl Mouse {
    pub fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let (own, (ready, wait)) = (shared.clone(), mpsc::channel());
        let thread = std::thread::Builder::new().name("input-mouse".into()).spawn(move || {
            djc_platform::boost_input_thread();
            if let Err(e) = listen(&own, ready) {
                log::warn!("the movement of the mouse cannot be read: {e}");
            }
        });
        let thread = thread.inspect_err(|e| log::error!("could not start the mouse thread: {e}")).ok();
        // Also ends when the thread gave up.
        _ = wait.recv();
        Self { shared, part: 0, thread }
    }

    /// Steps to the right and down, and notches of the wheel away from the player, since the last call.
    pub fn moved(&mut self) -> (i32, i32, i32) {
        let s = &self.shared;
        self.part += s.wheel.swap(0, Relaxed);
        let notches = self.part / NOTCH;
        self.part -= notches * NOTCH;
        (s.x.swap(0, Relaxed), s.y.swap(0, Relaxed), notches)
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        let id = self.shared.thread.load(Relaxed);
        if id != 0 {
            _ = unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

fn listen(shared: &Shared, ready: mpsc::Sender<()>) -> windows::core::Result<()> {
    // Messages need a window, but nobody has to see it.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }?;
    let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: window };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }?;
    shared.thread.store(unsafe { GetCurrentThreadId() }, Relaxed);
    drop(ready);
    let (mut message, mut place) = (MSG::default(), None);
    while unsafe { GetMessageW(&mut message, Some(HWND::default()), 0, 0) }.0 > 0 {
        if message.message == WM_INPUT {
            read(shared, HRAWINPUT(message.lParam.0 as _), &mut place);
        }
        unsafe { DispatchMessageW(&message) };
    }
    Ok(())
}

fn read(shared: &Shared, input: HRAWINPUT, place: &mut Option<(i32, i32)>) {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let header = size_of::<RAWINPUTHEADER>() as u32;
    let got = unsafe { GetRawInputData(input, RID_INPUT, Some(&raw mut raw as _), &mut size, header) };
    if got == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE.0 {
        return;
    }
    // SAFETY: the type says which one it is.
    let (mouse, buttons) = unsafe { (raw.data.mouse, raw.data.mouse.Anonymous.Anonymous) };
    let (x, y) = if mouse.usFlags.0 & ABSOLUTE != 0 {
        // Remote desktops and tablets send places from 0 to 65535, across about 2000 pixels.
        let now = (mouse.lLastX / 32, mouse.lLastY / 32);
        let was = place.replace(now).unwrap_or(now);
        (now.0 - was.0, now.1 - was.1)
    } else {
        (mouse.lLastX, mouse.lLastY)
    };
    shared.x.fetch_add(x, Relaxed);
    shared.y.fetch_add(y, Relaxed);
    if buttons.usButtonFlags & WHEEL != 0 {
        shared.wheel.fetch_add(buttons.usButtonData as i16 as i32, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_stops() {
        let mut mouse = Mouse::new();
        mouse.shared.wheel.store(-300, Relaxed);
        assert_eq!(mouse.moved().2, -2);
        mouse.shared.wheel.fetch_add(-60, Relaxed);
        assert_eq!(mouse.moved().2, -1, "half a notch was left");
        drop(mouse);
    }
}
