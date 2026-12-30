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
    let kinds: Vec<_> = kinds.iter().map(|(label, pattern)| (HSTRING::from(label), HSTRING::from(pattern))).collect();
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
