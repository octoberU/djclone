//! What the window needs from the system.

use winit::event_loop::EventLoop;
use winit::window::Window;

/// For messages to the player.
pub const LOG: &str = if cfg!(windows) { "userdata\\log.txt" } else { "userdata/log.txt" };

pub use imp::*;

#[cfg(windows)]
mod imp {
    use super::{EventLoop, Window};
    use std::sync::Arc;
    use winit::error::EventLoopError;
    use winit::event::{DeviceEvent, WindowEvent};
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    use winit::raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle,
    };
    use winit::window::{Icon, WindowAttributes};

    pub fn event_loop() -> Result<EventLoop<()>, EventLoopError> {
        EventLoop::new()
    }

    pub fn icon() -> Option<Icon> {
        // Embedded by build.rs.
        Icon::from_resource(1, None).ok()
    }

    /// Windows only needs the title.
    pub fn named(window: WindowAttributes) -> WindowAttributes {
        window
    }

    /// `djc_input` finds out everything by itself.
    pub fn event(_: &Window, _: &WindowEvent) {}
    pub fn device(_: &Window, _: &DeviceEvent) {}

    /// For `djc_platform`.
    pub fn handle(window: &Window) -> Option<isize> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        }
    }

    /// Winit only gives out the handle on the thread of the window.
    #[derive(Clone)]
    pub struct Target(pub Arc<Window>);

    impl HasWindowHandle for Target {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: only used to create a surface, which DirectX and Vulkan allow on any thread. The window lives as
            // long as this.
            unsafe { self.0.window_handle_any_thread() }
        }
    }

    impl HasDisplayHandle for Target {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Ok(DisplayHandle::windows())
        }
    }
}

/// X11 where it is there, which is nearly everywhere: with Wayland, programs cannot ask for the keyboard, only wait for
/// events, and those arrive with the pictures.
#[cfg(target_os = "linux")]
mod imp {
    use super::{EventLoop, Window};
    use djc_input::code;
    use std::sync::Arc;
    use winit::error::EventLoopError;
    use winit::event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
    use winit::keyboard::Key;
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
    use winit::platform::scancode::PhysicalKeyExtScancode;
    use winit::platform::x11::EventLoopBuilderExtX11;
    use winit::raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle,
    };
    use winit::window::{Icon, WindowAttributes};

    /// Desktops look for a `.desktop` file with this name.
    const NAME: &str = "djclone";

    pub fn event_loop() -> Result<EventLoop<()>, EventLoopError> {
        let mut events = EventLoop::builder();
        if x11rb::connect(None).is_ok() {
            events.with_x11();
        }
        events.build()
    }

    pub fn icon() -> Option<Icon> {
        const ICON: &[u8] = include_bytes!("../windows/icon.ico");
        // The largest picture is the last one, and its place in the file is at the end of its entry.
        let entry = ICON.get(6..)?.as_chunks::<16>().0.get(ICON[4] as usize - 1)?;
        let from = u32::from_le_bytes(entry[12..].try_into().ok()?) as usize;
        let picture = image::load_from_memory_with_format(&ICON[from..], image::ImageFormat::Png).ok()?.into_rgba8();
        let (w, h) = picture.dimensions();
        Icon::from_rgba(picture.into_raw(), w, h).ok()
    }

    pub fn named(window: WindowAttributes) -> WindowAttributes {
        use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
        let window = WindowAttributesExtX11::with_name(window, NAME, NAME);
        WindowAttributesExtWayland::with_name(window, NAME, NAME)
    }

    /// For `djc_platform`. 0 with Wayland, where windows have no number.
    pub fn handle(window: &Window) -> Option<isize> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(h) => Some(h.window as isize),
            RawWindowHandle::Xcb(h) => Some(h.window.get() as isize),
            _ => Some(0),
        }
    }

    /// Passes on what `djc_input` cannot ask for by itself.
    pub fn event(window: &Window, event: &WindowEvent) {
        match event {
            WindowEvent::Focused(false) => djc_input::forget_keys(),
            WindowEvent::KeyboardInput { event, .. } if !event.repeat && handle(window) == Some(0) => {
                let letter = match event.key_without_modifiers() {
                    Key::Character(s) => s.chars().next(),
                    _ => None,
                };
                if let Some(key) = event.physical_key.to_scancode() {
                    djc_input::typed(key, letter, event.state == ElementState::Pressed);
                }
            }
            WindowEvent::MouseInput { button, state, .. } if handle(window) == Some(0) => {
                let code = match button {
                    MouseButton::Left => code::LEFT_BUTTON,
                    MouseButton::Right => code::RIGHT_BUTTON,
                    MouseButton::Middle => code::MIDDLE_BUTTON,
                    MouseButton::Back => code::SIDE_BACK,
                    MouseButton::Forward => code::SIDE_FORWARD,
                    MouseButton::Other(_) => return,
                };
                djc_input::press(code, *state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } if handle(window) == Some(0) => {
                djc_input::rolled(match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 100.0,
                });
            }
            _ => {}
        }
    }

    /// The movement of the mouse, where the X server does not tell.
    pub fn device(window: &Window, event: &DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event
            && handle(window) == Some(0)
        {
            djc_input::slid(delta.0 as f32, delta.1 as f32);
        }
    }

    #[derive(Clone)]
    pub struct Target(pub Arc<Window>);

    impl HasWindowHandle for Target {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            self.0.window_handle()
        }
    }

    impl HasDisplayHandle for Target {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            self.0.display_handle()
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_window_has_an_icon() {
            assert!(super::icon().is_some());
        }
    }
}
