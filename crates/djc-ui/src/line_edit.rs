use crate::desk::{Clipboard, Key, Press};
use std::ops::Range;

/// Cursor and selection in a line of text, as byte positions on character boundaries.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LineEdit {
    cursor: usize,
    /// The other end of the selection.
    anchor: usize,
}

fn before(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}
fn after(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}
fn word_before(text: &str, at: usize) -> usize {
    let head = text[..at].trim_end();
    head.char_indices().rev().find(|(_, c)| c.is_whitespace()).map_or(0, |(i, c)| i + c.len_utf8())
}
fn word_after(text: &str, at: usize) -> usize {
    let tail = &text[at..];
    let word = tail.find(char::is_whitespace).unwrap_or(tail.len());
    at + word + (tail[word..].len() - tail[word..].trim_start().len())
}

impl LineEdit {
    /// Selects everything. The cursor is out of range until `clamp` is called.
    pub fn all() -> Self {
        Self { cursor: usize::MAX, anchor: 0 }
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// Moves the cursor back into range after the text has changed.
    pub fn clamp(&mut self, text: &str) {
        for p in [&mut self.cursor, &mut self.anchor] {
            *p = (*p).min(text.len());
            while !text.is_char_boundary(*p) {
                *p -= 1;
            }
        }
    }

    pub fn place(&mut self, at: usize, select: bool) {
        self.cursor = at;
        if !select {
            self.anchor = at;
        }
    }

    pub fn insert(&mut self, text: &mut String, new: &str) {
        let r = self.selection();
        text.replace_range(r.clone(), new);
        self.place(r.start + new.len(), false);
    }

    /// Returns whether the key was used for editing.
    pub fn key(&mut self, k: Press, text: &mut String, clipboard: &mut dyn Clipboard) -> bool {
        let (ctrl, shift) = (k.mods.ctrl, k.mods.shift);
        if k.mods.alt {
            return false;
        }
        let selected = !self.selection().is_empty();
        match k.key {
            // Without Shift, an arrow collapses the selection to that side.
            Key::Left if selected && !shift && !ctrl => self.place(self.selection().start, false),
            Key::Right if selected && !shift && !ctrl => self.place(self.selection().end, false),
            Key::Left => {
                self.place(if ctrl { word_before(text, self.cursor) } else { before(text, self.cursor) }, shift)
            }
            Key::Right => {
                self.place(if ctrl { word_after(text, self.cursor) } else { after(text, self.cursor) }, shift)
            }
            Key::Home => self.place(0, shift),
            Key::End => self.place(text.len(), shift),
            Key::Backspace | Key::Delete => {
                if !selected {
                    let to = match (k.key, ctrl) {
                        (Key::Backspace, false) => before(text, self.cursor),
                        (Key::Backspace, true) => word_before(text, self.cursor),
                        (_, false) => after(text, self.cursor),
                        (_, true) => word_after(text, self.cursor),
                    };
                    self.place(to, true);
                }
                self.insert(text, "");
            }
            Key::Char('a') if ctrl => *self = Self { cursor: text.len(), anchor: 0 },
            Key::Char('c' | 'x') if ctrl => {
                if selected {
                    clipboard.set(&text[self.selection()]);
                    if k.key == Key::Char('x') {
                        self.insert(text, "");
                    }
                }
            }
            Key::Char('v') if ctrl => {
                if let Some(new) = clipboard.get() {
                    // Line breaks become spaces.
                    let new = new.split(['\r', '\n', '\t']).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
                    self.insert(text, &new.chars().filter(|c| !c.is_control()).collect::<String>());
                }
            }
            // Letters arrive as typed text. Consume the key so that it does not trigger a shortcut as well.
            Key::Char(_) | Key::Space => return !ctrl,
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Mods;

    #[derive(Default)]
    struct Board(String);
    impl Clipboard for Board {
        fn get(&mut self) -> Option<String> {
            Some(self.0.clone())
        }
        fn set(&mut self, t: &str) {
            self.0 = t.into();
        }
    }

    fn run(start: &str, keys: &[(Key, Mods)], board: &mut Board) -> (String, LineEdit) {
        let mut text = start.to_string();
        let mut e = LineEdit { cursor: text.len(), anchor: text.len() };
        for &(key, mods) in keys {
            e.key(Press { key, mods, repeat: false }, &mut text, board);
        }
        (text, e)
    }

    #[test]
    fn letters_of_any_size_move_and_delete_whole() {
        let b = &mut Board::default();
        assert_eq!(run("夏のé", &[(Key::Left, Mods::NONE), (Key::Backspace, Mods::NONE)], b).0, "夏é");
        assert_eq!(
            run("夏", &[(Key::Backspace, Mods::NONE), (Key::Backspace, Mods::NONE), (Key::Delete, Mods::NONE)], b).0,
            ""
        );
        assert_eq!(run("one two  three", &[(Key::Backspace, Mods::CTRL)], b).0, "one two  ");
        assert_eq!(run("one two  three", &[(Key::Home, Mods::NONE), (Key::Delete, Mods::CTRL)], b).0, "two  three");
    }

    #[test]
    fn selections_copy_cut_and_paste() {
        let b = &mut Board::default();
        let (text, _) = run(
            "Night Bus",
            &[
                (Key::Left, Mods::CTRL_SHIFT),
                (Key::Char('x'), Mods::CTRL),
                (Key::Home, Mods::NONE),
                (Key::Char('v'), Mods::CTRL),
            ],
            b,
        );
        assert_eq!(text, "BusNight ");
        b.0 = "two\r\nlines\n".into();
        assert_eq!(run("x", &[(Key::Char('a'), Mods::CTRL), (Key::Char('v'), Mods::CTRL)], b).0, "two lines");
        let (_, e) = run("abc", &[(Key::Left, Mods::SHIFT), (Key::Left, Mods::SHIFT), (Key::Left, Mods::NONE)], b);
        assert_eq!(e.cursor(), 1, "the selection collapses to its start");
    }
}
