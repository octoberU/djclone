use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WindowHandle,
    XlibDisplayHandle, XlibWindowHandle,
};
use std::path::PathBuf;

/// The number of an X11 window, which is all a dialog needs to stay in front of it.
struct Owner(isize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the number is only passed on as text.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Xlib(XlibWindowHandle::new(self.0 as _))) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: without a connection there is nothing that could be used after it was closed.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0))) })
    }
}

/// The dialog of the desktop, over its portal, or `zenity` if there is no portal.
pub fn pick(owner: isize, title: &str, kinds: &[(String, String)]) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    for (label, pattern) in kinds {
        dialog = dialog.add_filter(label, &endings(pattern));
    }
    if owner != 0 {
        dialog = dialog.set_parent(&Owner(owner));
    }
    dialog.pick_file()
}

/// `*.mp3;*.wav` as endings. File names have upper and lower case here, so both are listed.
fn endings(pattern: &str) -> Vec<String> {
    let plain = pattern.split(';').map(|p| p.trim_start_matches("*."));
    plain.flat_map(|e| [e.to_lowercase(), e.to_uppercase()]).filter(|e| !e.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn patterns_become_endings_in_both_cases() {
        assert_eq!(super::endings("*.mp3;*.WAV"), ["mp3", "MP3", "wav", "WAV"]);
        assert_eq!(super::endings("*.*"), ["*", "*"]);
    }
}
