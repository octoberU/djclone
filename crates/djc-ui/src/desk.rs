//! Mouse, keyboard and text input for the editor screens.
//!
//! Immediate mode: controls are drawn and ask for input in the same call. [`Desk`] keeps one frame of input, plus which
//! control is held and which has the focus.

use crate::canvas::Rect;
use crate::line_edit::LineEdit;
use glam::Vec2;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Unshifted, lower case.
    Char(char),
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Mods {
    pub const NONE: Self = Self { ctrl: false, shift: false, alt: false };
    pub const CTRL: Self = Self { ctrl: true, ..Self::NONE };
    pub const SHIFT: Self = Self { shift: true, ..Self::NONE };
    pub const CTRL_SHIFT: Self = Self { ctrl: true, shift: true, alt: false };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub key: Key,
    pub mods: Mods,
    /// Auto-repeat of a held key.
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    Sideways,
}

/// Identifies a control across frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(u64);

impl Id {
    pub fn new(name: impl Hash) -> Self {
        let mut h = DefaultHasher::new();
        name.hash(&mut h);
        Self(h.finish())
    }
}

/// State of the left button on a control.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    pub hover: bool,
    /// Pressed on the control and still down, even if the pointer has left it.
    pub held: bool,
    pub started: bool,
    /// Released over the control.
    pub clicked: bool,
    /// 2 for the second press of a double click.
    pub count: u32,
}

#[derive(Default)]
pub struct Desk {
    /// In layout units.
    pub pointer: Vec2,
    pub mods: Mods,
    /// Seconds since the last mouse input.
    pub still: f32,
    /// Set while drawing controls behind a dialog, which get no input then.
    pub blocked: bool,
    /// Pointer shape, set by the control under it.
    pub cursor: Cursor,
    /// Where to show IME text, while a text field has the focus.
    pub typing_at: Option<Rect>,
    /// IME text being composed.
    pub composing: String,
    /// Text in the focused number field, which may not be a valid number yet.
    pub draft: String,
    /// Cursor and selection of the focused text field.
    pub(crate) edit: LineEdit,
    present: bool,
    down: [bool; 3],
    pressed: [bool; 3],
    released: [bool; 3],
    count: u32,
    last_press: (Vec2, f32),
    wheel: f32,
    keys: Vec<Press>,
    text: String,
    dropped: Vec<PathBuf>,
    held: Option<Id>,
    focus: Option<Id>,
    /// Focusable controls in drawing order, for Tab.
    order: Vec<Id>,
}

const DOUBLE_CLICK: f32 = 0.4;

/// Input from the window.
impl Desk {
    pub fn moved(&mut self, to: Vec2) {
        if self.pointer.distance_squared(to) > 0.01 {
            self.still = 0.0;
        }
        (self.pointer, self.present) = (to, true);
    }
    pub fn left(&mut self) {
        self.present = false;
    }
    pub fn button(&mut self, b: MouseButton, down: bool) {
        self.still = 0.0;
        self.down[b as usize] = down;
        if !down {
            self.released[b as usize] = true;
            return;
        }
        self.pressed[b as usize] = true;
        if b == MouseButton::Left {
            let (at, age) = self.last_press;
            self.count = if age < DOUBLE_CLICK && at.distance(self.pointer) < 8.0 { self.count + 1 } else { 1 };
            self.last_press = (self.pointer, 0.0);
        }
    }
    /// In notches, positive away from the user.
    pub fn wheel(&mut self, notches: f32) {
        self.still = 0.0;
        self.wheel += notches;
    }
    pub fn key(&mut self, press: Press) {
        self.keys.push(press);
    }
    pub fn typed(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|c| !c.is_control()));
    }
    pub fn drop_file(&mut self, path: PathBuf) {
        self.dropped.push(path);
    }

    /// The window lost the focus. Buttons and keys count as released, since their release events will not arrive.
    pub fn lost(&mut self) {
        self.clear();
        (self.down, self.held, self.mods) = ([false; 3], None, Mods::NONE);
        self.composing.clear();
    }

    /// Drops this frame's input, for example during a screen transition.
    pub fn clear(&mut self) {
        self.keys.clear();
        self.text.clear();
        self.dropped.clear();
        (self.pressed, self.released, self.wheel) = ([false; 3], [false; 3], 0.0);
    }

    /// Also drops focus and held control, for a new screen.
    pub fn reset(&mut self) {
        self.clear();
        (self.held, self.focus, self.blocked) = (None, None, false);
        self.order.clear();
    }

    pub fn begin_frame(&mut self) {
        (self.cursor, self.typing_at) = (Cursor::Arrow, None);
        self.order.clear();
        self.blocked = false;
    }

    pub fn end_frame(&mut self, dt: f32) {
        self.still += dt;
        self.last_press.1 += dt;
        for (mods, back) in [(Mods::NONE, false), (Mods::SHIFT, true)] {
            if self.take(Key::Tab, mods) {
                self.focus_next(back);
            }
        }
        // A click that no control took clears the focus.
        if self.pressed[0] {
            self.focus = None;
        }
        // So does removing the focused control.
        if self.focus.is_some_and(|f| !self.order.contains(&f)) {
            self.focus = None;
        }
        if !self.down[0] {
            self.held = None;
        }
        self.clear();
    }

    fn focus_next(&mut self, back: bool) {
        if self.order.is_empty() {
            return;
        }
        let n = self.order.len();
        let at = self.focus.and_then(|f| self.order.iter().position(|o| *o == f));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.set_focus(Some(self.order[next]));
    }
}

/// Queries from the controls.
impl Desk {
    pub fn over(&self, r: Rect) -> bool {
        self.present && !self.blocked && r.contains(self.pointer)
    }

    pub fn touch(&mut self, id: Id, r: Rect) -> Touch {
        let mine = self.held == Some(id);
        let hover = self.over(r) && (mine || self.held.is_none());
        let started = hover && self.pressed[0] && !mine;
        if started {
            // Consume the press, so that no other control at this place gets it.
            self.pressed[0] = false;
            self.held = Some(id);
            if self.focus != Some(id) {
                self.focus = None;
            }
        }
        let held = (mine || started) && !self.blocked;
        Touch {
            hover,
            held: held && self.down[0],
            started,
            clicked: held && hover && self.released[0],
            count: self.count,
        }
    }

    /// Whether a button was pressed over an area. Consumes the press.
    pub fn pressed(&mut self, b: MouseButton, r: Rect) -> bool {
        self.over(r) && std::mem::take(&mut self.pressed[b as usize])
    }

    /// Wheel notches over an area. Consumes them.
    pub fn wheel_over(&mut self, r: Rect) -> f32 {
        if self.over(r) { std::mem::take(&mut self.wheel) } else { 0.0 }
    }

    /// Whether a key was pressed with exactly these modifiers. Consumes the press. Auto-repeat is ignored, see
    /// [`Self::take_repeating`].
    pub fn take(&mut self, key: Key, mods: Mods) -> bool {
        self.find(key, mods, false) > 0
    }
    /// Number of presses including auto-repeat.
    pub fn take_repeating(&mut self, key: Key, mods: Mods) -> usize {
        self.find(key, mods, true)
    }
    fn find(&mut self, key: Key, mods: Mods, repeats: bool) -> usize {
        if self.blocked {
            return 0;
        }
        let before = self.keys.len();
        self.keys.retain(|k| !(k.key == key && k.mods == mods && (repeats || !k.repeat)));
        before - self.keys.len()
    }

    pub fn take_dropped(&mut self) -> Vec<PathBuf> {
        if self.blocked { vec![] } else { std::mem::take(&mut self.dropped) }
    }

    pub fn focused(&self, id: Id) -> bool {
        self.focus == Some(id)
    }
    /// A text field has the focus, so plain letters are not shortcuts.
    pub fn typing(&self) -> bool {
        self.focus.is_some()
    }
    pub fn set_focus(&mut self, id: Option<Id>) {
        if self.focus != id {
            self.focus = id;
            // Select all on focus. The range is clamped to the text on the first draw.
            self.edit = LineEdit::all();
            self.composing.clear();
        }
    }

    /// Handles focus, keys and typing for a text field. Returns whether the text changed. `locate` maps a horizontal
    /// position to the nearest byte position in the text.
    pub fn edit_line(
        &mut self,
        id: Id,
        r: Rect,
        text: &mut String,
        clipboard: &mut dyn Clipboard,
        locate: impl FnOnce(f32) -> usize,
    ) -> bool {
        if !self.blocked {
            self.order.push(id);
        }
        let t = self.touch(id, r);
        if t.hover {
            self.cursor = Cursor::Text;
        }
        if t.started && !self.focused(id) {
            self.set_focus(Some(id));
        }
        if !self.focused(id) || self.blocked {
            return false;
        }
        self.typing_at = Some(r);
        self.edit.clamp(text);
        if t.started || t.held {
            let at = locate(self.pointer.x);
            match (t.started, t.count) {
                (true, 2..) => self.edit = LineEdit::all(),
                (true, _) => self.edit.place(at, self.mods.shift),
                (false, 1) => self.edit.place(at, true),
                _ => {}
            }
            self.edit.clamp(text);
        }
        let before = text.clone();
        let mut left = vec![];
        for k in std::mem::take(&mut self.keys) {
            if !self.edit.key(k, text, clipboard) {
                left.push(k);
            }
        }
        self.keys = left;
        if !self.text.is_empty() {
            self.edit.insert(text, &std::mem::take(&mut self.text));
        }
        *text != before
    }

    /// Cursor and selection of the focused text field, as byte positions.
    pub fn selection(&self) -> (usize, std::ops::Range<usize>) {
        (self.edit.cursor(), self.edit.selection())
    }
}

pub trait Clipboard {
    fn get(&mut self) -> Option<String>;
    fn set(&mut self, text: &str);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    struct NoClipboard;
    impl Clipboard for NoClipboard {
        fn get(&mut self) -> Option<String> {
            None
        }
        fn set(&mut self, _: &str) {}
    }

    const A: Rect = Rect::new(0.0, 0.0, 100.0, 40.0);
    const B: Rect = Rect::new(0.0, 50.0, 100.0, 40.0);

    fn frame(d: &mut Desk, run: impl FnOnce(&mut Desk)) {
        d.begin_frame();
        run(d);
        d.end_frame(0.01);
    }

    #[test]
    fn a_click_needs_press_and_release_on_the_same_control() {
        let (a, b) = (Id::new("a"), Id::new("b"));
        let mut d = Desk::default();
        d.moved(vec2(50.0, 20.0));
        d.button(MouseButton::Left, true);
        frame(&mut d, |d| {
            assert!(d.touch(a, A).started);
            assert!(!d.touch(b, A).started, "one press starts one control");
        });
        d.moved(vec2(50.0, 70.0));
        frame(&mut d, |d| {
            assert!(d.touch(a, A).held, "still held outside");
            assert!(!d.touch(b, B).hover, "others ignore the pointer meanwhile");
        });
        d.button(MouseButton::Left, false);
        frame(&mut d, |d| assert!(!d.touch(a, A).clicked && !d.touch(b, B).clicked));
        // Press and release within one frame still count.
        d.button(MouseButton::Left, true);
        d.button(MouseButton::Left, false);
        frame(&mut d, |d| assert!(d.touch(b, B).clicked));
        frame(&mut d, |d| assert!(!d.touch(b, B).clicked));
    }

    #[test]
    fn dialogs_block_what_is_behind_them() {
        let mut d = Desk::default();
        d.moved(vec2(50.0, 20.0));
        d.button(MouseButton::Left, true);
        d.key(Press { key: Key::Enter, mods: Mods::NONE, repeat: false });
        frame(&mut d, |d| {
            d.blocked = true;
            assert!(!d.touch(Id::new("a"), A).started && !d.take(Key::Enter, Mods::NONE));
            d.blocked = false;
            assert!(d.touch(Id::new("ok"), A).started && d.take(Key::Enter, Mods::NONE));
        });
    }

    #[test]
    fn typing_goes_to_the_focused_field_and_tab_moves_on() {
        let (a, b) = (Id::new("a"), Id::new("b"));
        let (mut one, mut two) = (String::from("old"), String::new());
        let mut d = Desk::default();
        let run = |d: &mut Desk, one: &mut String, two: &mut String| {
            frame(d, |d| {
                d.edit_line(a, A, one, &mut NoClipboard, |_| 0);
                d.edit_line(b, B, two, &mut NoClipboard, |_| 0);
            })
        };
        d.typed("x");
        run(&mut d, &mut one, &mut two);
        assert_eq!((one.as_str(), two.as_str()), ("old", ""), "no field has the keyboard yet");
        let tab = Press { key: Key::Tab, mods: Mods::NONE, repeat: false };
        d.key(tab);
        run(&mut d, &mut one, &mut two);
        d.typed("新しい");
        run(&mut d, &mut one, &mut two);
        assert_eq!(one, "新しい", "a field entered with Tab is replaced by typing");
        d.key(tab);
        run(&mut d, &mut one, &mut two);
        d.typed("B");
        run(&mut d, &mut one, &mut two);
        assert_eq!(two, "B");
        // The text may become shorter than the cursor position, for example by undo.
        two.clear();
        d.key(Press { key: Key::Backspace, mods: Mods::NONE, repeat: false });
        run(&mut d, &mut one, &mut two);
        assert_eq!(two, "");
    }
}
