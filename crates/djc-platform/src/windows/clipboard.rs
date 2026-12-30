mod imp {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;

    const TEXT: u32 = CF_UNICODETEXT.0 as u32;

    /// The open clipboard. No other program can use it until this is dropped.
    struct Clipboard;

    impl Clipboard {
        /// Retries for up to 25 ms if another program has it open. Not longer, because this blocks drawing.
        fn open() -> Option<Self> {
            let start = Instant::now();
            loop {
                // Without an owner window, SetClipboardData fails after EmptyClipboard.
                if unsafe { OpenClipboard(Some(GetActiveWindow())) }.is_ok() {
                    return Some(Self);
                }
                if start.elapsed() > Duration::from_millis(25) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        }
    }

    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe { _ = CloseClipboard() };
        }
    }

    /// Line ends are as the other program wrote them, often CRLF.
    pub fn clipboard_text() -> Option<String> {
        unsafe {
            IsClipboardFormatAvailable(TEXT).ok()?;
            let _open = Clipboard::open()?;
            // The memory belongs to the clipboard and is only valid until it is closed.
            read(HGLOBAL(GetClipboardData(TEXT).ok()?.0))
        }
    }

    /// False if the clipboard could not be changed.
    pub fn set_clipboard_text(text: &str) -> bool {
        unsafe {
            let Some(memory) = store(text) else { return false };
            let done = Clipboard::open().is_some_and(|_open| {
                EmptyClipboard().is_ok() && SetClipboardData(TEXT, Some(HANDLE(memory.0))).is_ok()
            });
            // Windows owns the memory once SetClipboardData succeeded.
            if !done {
                _ = GlobalFree(Some(memory));
            }
            done
        }
    }

    unsafe fn read(memory: HGLOBAL) -> Option<String> {
        unsafe {
            let data = GlobalLock(memory).cast::<u16>();
            if data.is_null() {
                return None;
            }
            let text = until_nul(std::slice::from_raw_parts(data, GlobalSize(memory) / 2));
            _ = GlobalUnlock(memory);
            Some(text)
        }
    }

    /// The caller owns the memory.
    unsafe fn store(text: &str) -> Option<HGLOBAL> {
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).ok()?;
            let data = GlobalLock(memory).cast::<u16>();
            if data.is_null() {
                _ = GlobalFree(Some(memory));
                return None;
            }
            data.copy_from_nonoverlapping(units.as_ptr(), units.len());
            _ = GlobalUnlock(memory);
            Some(memory)
        }
    }

    /// The block can be larger than the text, and the terminator can be missing.
    fn until_nul(units: &[u16]) -> String {
        String::from_utf16_lossy(units.split(|&u| u == 0).next().unwrap_or_default())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // The tests do not touch the real clipboard.

        #[test]
        fn text_survives_the_trip_through_shared_memory() {
            for text in ["", "plain", "two\r\nlines", "パステルハウス 🎧"] {
                unsafe {
                    let memory = store(text).unwrap();
                    assert_eq!(read(memory).as_deref(), Some(text));
                    _ = GlobalFree(Some(memory));
                }
            }
        }

        #[test]
        fn text_ends_at_the_terminator_or_the_end_of_the_memory() {
            let units = |s: &str| s.encode_utf16().collect::<Vec<_>>();
            assert_eq!(until_nul(&units("song\0junk\0")), "song");
            assert_eq!(until_nul(&units("song")), "song");
            assert_eq!(until_nul(&[]), "");
            // Half a surrogate pair.
            assert_eq!(until_nul(&[0x41, 0xD83C]), "A\u{FFFD}");
        }
    }
}

pub use imp::*;
