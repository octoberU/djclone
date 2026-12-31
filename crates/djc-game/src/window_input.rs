//! Passes the window's mouse, keyboard and dropped files on to [`Desk`](djc_ui::Desk), and shows the pointer it
//! asks for. The deck and the game's own keys are read directly by `djc-input`, which is faster.

use crate::app::App;
use djc_ui::{Cursor, Key, Mods, MouseButton, Press};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key as WinitKey, NamedKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorGrabMode, CursorIcon, Window};

/// What the window was last told, since telling it every frame is slow.
#[derive(Default)]
pub struct WindowInput {
    visible: Option<bool>,
    cursor: Cursor,
    typing: bool,
    held: bool,
}

fn named(k: NamedKey) -> Option<Key> {
    Some(match k {
        NamedKey::Space => Key::Space,
        NamedKey::Enter => Key::Enter,
        NamedKey::Escape => Key::Escape,
        NamedKey::Tab => Key::Tab,
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::F1 => Key::F(1),
        NamedKey::F2 => Key::F(2),
        NamedKey::F3 => Key::F(3),
        NamedKey::F4 => Key::F(4),
        NamedKey::F5 => Key::F(5),
        NamedKey::F6 => Key::F(6),
        NamedKey::F7 => Key::F(7),
        NamedKey::F8 => Key::F(8),
        _ => return None,
    })
}

impl WindowInput {
    pub fn event(&mut self, window: &Window, app: &mut App, event: &WindowEvent) {
        let playing = app.playing();
        let desk = &mut app.cx.desk;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let size = window.inner_size();
                let at = App::locate((size.width, size.height), position.x, position.y);
                if !playing && desk.pointer.distance_squared(at) > 0.01 {
                    app.cx.controller = None;
                }
                desk.moved(at);
            }
            WindowEvent::CursorLeft { .. } => desk.left(),
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    winit::event::MouseButton::Left => MouseButton::Left,
                    winit::event::MouseButton::Right => MouseButton::Right,
                    winit::event::MouseButton::Middle => MouseButton::Middle,
                    _ => return,
                };
                if !playing {
                    app.cx.controller = None;
                }
                desk.button(button, *state == ElementState::Pressed);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !playing {
                    app.cx.controller = None;
                }
                desk.wheel(match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 100.0,
                });
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                desk.mods = Mods { ctrl: s.control_key(), shift: s.shift_key(), alt: s.alt_key() };
            }
            // Windows replays held keys when the window regains focus. Those are not presses.
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                app.cx.controller = None;
                let mods = desk.mods;
                let key = match event.key_without_modifiers() {
                    WinitKey::Named(k) => named(k),
                    WinitKey::Character(s) => s.chars().next().and_then(|c| c.to_lowercase().next()).map(Key::Char),
                    _ => None,
                };
                if let Some(key) = key {
                    desk.key(Press { key, mods, repeat: event.repeat });
                }
                // Ctrl and Alt together are AltGr, which types characters on many keyboards.
                if let Some(text) = event.text.as_ref().filter(|_| mods.ctrl == mods.alt) {
                    desk.typed(text);
                }
            }
            WindowEvent::Ime(Ime::Preedit(text, _)) => desk.composing = text.clone(),
            WindowEvent::Ime(Ime::Commit(text)) => {
                desk.composing.clear();
                desk.typed(text);
            }
            WindowEvent::DroppedFile(path) => desk.drop_file(path.clone()),
            _ => {}
        }
    }

    /// Shows the pointer the screen wants, and allows the input method only where text can be typed.
    pub fn show(&mut self, window: &Window, app: &App) {
        let desk = &app.cx.desk;
        let visible = app.show_pointer();
        if self.visible != Some(visible) {
            self.visible = Some(visible);
            window.set_cursor_visible(visible);
        }
        let held = app.holds_mouse();
        if self.held != held {
            self.held = held;
            // Otherwise it would leave the window, and a click there would leave the song.
            let done = if held {
                window
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
            } else {
                window.set_cursor_grab(CursorGrabMode::None)
            };
            if let Err(e) = done {
                log::warn!("the mouse cannot be held: {e}");
            }
        }
        if self.cursor != desk.cursor {
            self.cursor = desk.cursor;
            window.set_cursor(match desk.cursor {
                Cursor::Arrow => CursorIcon::Default,
                Cursor::Hand => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Sideways => CursorIcon::EwResize,
            });
        }
        let typing = desk.typing_at.is_some();
        if self.typing != typing {
            self.typing = typing;
            window.set_ime_allowed(typing);
        }
        if let Some(r) = desk.typing_at {
            let size = window.inner_size();
            // The inverse of App::locate.
            let (a, b) = (
                App::locate((size.width, size.height), 0.0, 0.0),
                App::locate((size.width, size.height), size.width as f64, size.height as f64),
            );
            let k = djc_ui::vec2(size.width as f32, size.height as f32) / (b - a);
            window.set_ime_cursor_area(
                PhysicalPosition::new((r.x - a.x) * k.x, (r.y - a.y) * k.y),
                PhysicalSize::new(r.w * k.x, r.h * k.y),
            );
        }
    }
}
