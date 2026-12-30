use arboard::Clipboard;
use std::sync::{Mutex, MutexGuard};

/// Kept for as long as the game runs: the text is with the program that copied it, and goes away with it.
static CLIPBOARD: Mutex<Option<Clipboard>> = Mutex::new(None);

fn clipboard() -> MutexGuard<'static, Option<Clipboard>> {
    let mut there = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
    if there.is_none() {
        *there = Clipboard::new().inspect_err(|e| log::warn!("clipboard: {e}")).ok();
    }
    there
}

pub fn clipboard_text() -> Option<String> {
    clipboard().as_mut()?.get_text().ok()
}

/// False if the clipboard could not be changed.
pub fn set_clipboard_text(text: &str) -> bool {
    clipboard().as_mut().is_some_and(|c| c.set_text(text).is_ok())
}
