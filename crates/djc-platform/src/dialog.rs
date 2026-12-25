use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The Windows file dialog, on its own thread so the game keeps drawing.
pub struct FilePicker {
    /// `None` once the answer was returned.
    answer: Option<Receiver<Option<PathBuf>>>,
}

impl FilePicker {
    /// `owner` is the HWND of the game window (0 for none), which is disabled while the dialog is open. `kinds` are
    /// the file types to choose from, as (label, "*.mp3;*.wav").
    pub fn open(owner: isize, title: &str, kinds: &[(&str, &str)]) -> Self {
        let title = title.to_owned();
        let kinds: Vec<_> = kinds.iter().map(|(label, pattern)| (label.to_string(), pattern.to_string())).collect();
        Self::run(move || imp::pick(owner, &title, &kinds))
    }

    fn run(pick: impl FnOnce() -> Option<PathBuf> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        // If the thread does not start or panics, `tx` is dropped and `poll` reports a cancel.
        _ = std::thread::Builder::new().name("file picker".into()).spawn(move || _ = tx.send(pick()));
        Self { answer: Some(rx) }
    }

    /// `None` while the dialog is open, `Some(None)` if it was cancelled or could not be shown. Gives the answer once,
    /// then `None` again.
    pub fn poll(&mut self) -> Option<Option<PathBuf>> {
        let answer = match self.answer.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.answer = None;
        Some(answer)
    }
}

mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PCWSTR, Result};

    /// Uninitialises COM on this thread when dropped.
    struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    /// Enables the game window again when dropped. The dialog normally does that itself, but if it fails half-way the
    /// game would never get input again.
    struct Owner(HWND);

    impl Drop for Owner {
        fn drop(&mut self) {
            unsafe { _ = EnableWindow(self.0, true) };
        }
    }

    pub fn pick(owner: isize, title: &str, kinds: &[(String, String)]) -> Option<PathBuf> {
        let owner = HWND(owner as *mut _);
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().ok()?;
            let _apartment = Apartment;
            // False if there is no window, or if something else has disabled it.
            let _owner = IsWindowEnabled(owner).as_bool().then(|| Owner(owner));
            show(owner, title, kinds).ok()
        }
    }

    unsafe fn show(owner: HWND, title: &str, kinds: &[(String, String)]) -> Result<PathBuf> {
        let kinds: Vec<_> =
            kinds.iter().map(|(label, pattern)| (HSTRING::from(label), HSTRING::from(pattern))).collect();
        let filters: Vec<_> = kinds
            .iter()
            .map(|(label, pattern)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(label.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            })
            .collect();
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            if !filters.is_empty() {
                dialog.SetFileTypes(&filters)?;
            }
            // Also an error when cancelled.
            dialog.Show(Some(owner))?;
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = OsString::from_wide(name.as_wide()).into();
            CoTaskMemFree(Some(name.0.cast()));
            Ok(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // The tests never open the real dialog.

    fn wait(picker: &mut FilePicker) -> Option<PathBuf> {
        (0..1000)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                picker.poll()
            })
            .expect("the picker never answered")
    }

    #[test]
    fn answers_once_and_only_when_closed() {
        let (close, closed) = channel();
        let mut picker = FilePicker::run(move || closed.recv().ok());
        assert_eq!(picker.poll(), None);
        close.send(PathBuf::from("song.mp3")).unwrap();
        assert_eq!(wait(&mut picker), Some("song.mp3".into()));
        assert_eq!(picker.poll(), None);
    }

    #[test]
    fn a_dead_thread_counts_as_cancelled() {
        let mut picker = FilePicker::run(|| panic!("on purpose"));
        assert_eq!(wait(&mut picker), None);
        assert_eq!(picker.poll(), None);
    }
}
