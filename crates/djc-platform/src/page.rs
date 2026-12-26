use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

/// Opens a web page in the browser of the player.
pub fn open_page(url: &str) -> std::io::Result<()> {
    // Windows would start programs and open files the same way.
    if !url.starts_with("https://") {
        return Err(std::io::Error::other(format!("{url} is not a web page")));
    }
    let done = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), None, SW_SHOWNORMAL) };
    // Values up to 32 are errors.
    if done.0 as usize > 32 { Ok(()) } else { Err(std::io::Error::other(format!("error {}", done.0 as usize))) }
}
