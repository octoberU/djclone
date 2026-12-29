//! PS3 turntables can expose either Santroller WinUSB or a standard HID gamepad interface.

use crate::RawPad;

/// Bytes in one report.
const REPORT: usize = 27;

/// Converts a PS3 report to the XInput fields. Santroller builds both from the same readings, so directions and
/// platter units already match.
pub fn decode(report: &[u8]) -> Option<RawPad> {
    let r: &[u8; REPORT] = report.get(..REPORT)?.try_into().ok()?;
    let mut buttons = 0;
    // Square is blue, cross green, circle red, triangle euphoria. Then select and start.
    for (byte, bit, mask) in [
        (0, 0x01, 0x4000),
        (0, 0x02, 0x1000),
        (0, 0x04, 0x2000),
        (0, 0x08, 0x8000),
        (1, 0x01, 0x0020),
        (1, 0x02, 0x0010),
    ] {
        if r[byte] & bit != 0 {
            buttons |= mask;
        }
    }
    // D-pad: 0 is up, then clockwise in steps of 45 degrees. Above 7 is released.
    const UP: u16 = 1;
    const DOWN: u16 = 2;
    const LEFT: u16 = 4;
    const RIGHT: u16 = 8;
    let compass = [UP, UP | RIGHT, RIGHT, RIGHT | DOWN, DOWN, DOWN | LEFT, LEFT, LEFT | UP];
    buttons |= compass.get((r[2] & 0x0f) as usize).copied().unwrap_or(0);
    // The platter can be on either side of the deck. The empty side reads 128.
    let table = |byte: u8| byte as i16 - 128;
    let platter = if table(r[5]) != 0 { table(r[5]) } else { table(r[6]) };
    let ten_bits = |at: usize| ((u16::from_le_bytes([r[at], r[at + 1]]) & 0x3ff) as i16 - 512) * 64;
    Some(RawPad { packet: 0, buttons, platter, effects: ten_bits(19), fader: ten_bits(21) })
}

/// Windows prepends a zero report ID to unnumbered HID input reports.
fn decode_hid(bytes: &[u8]) -> Option<RawPad> {
    match bytes {
        [0, body @ ..] if body.len() == REPORT => decode(body),
        body if body.len() == REPORT => decode(body),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    /// No deck in PS3 mode is plugged in.
    Missing,
    /// Another program has it open. WinUSB allows only one.
    Busy,
    Failed(String),
}

pub use device::Deck;

mod device {
    use super::{OpenError, REPORT, decode};
    use crate::RawPad;
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows::Win32::Devices::Usb::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::*;
    use windows::core::{GUID, PCWSTR};

    /// Device interface GUID that Santroller registers.
    const SANTROLLER: GUID = GUID::from_u128(0xdf59037d_7c92_4155_ac12_7d700a313d79);
    // GUID_DEVINTERFACE_HID. Retail wireless receivers register here.
    const HID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
    /// USB ids of the PS3 DJ Hero turntable.
    const TURNTABLE: &str = "vid_12ba&pid_0140";
    const PIPE_IN: u8 = 0x81;
    /// Read timeout, so the thread notices when it should stop.
    static TIMEOUT_MS: u32 = 200;

    pub struct Deck {
        file: HANDLE,
        usb: Option<WINUSB_INTERFACE_HANDLE>,
    }

    impl Deck {
        pub fn open() -> Result<Self, OpenError> {
            let (path, hid) = match find(&SANTROLLER) {
                Some(path) => (path, false),
                None => (find(&HID).ok_or(OpenError::Missing)?, true),
            };
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let failed = |e: windows::core::Error| match e.code() {
                c if c == ERROR_ACCESS_DENIED.to_hresult() || c == ERROR_SHARING_VIOLATION.to_hresult() => {
                    OpenError::Busy
                }
                c if c == ERROR_FILE_NOT_FOUND.to_hresult() => OpenError::Missing,
                _ => OpenError::Failed(e.to_string()),
            };
            unsafe {
                let access = if hid { GENERIC_READ.0 } else { (GENERIC_READ | GENERIC_WRITE).0 };
                let file = CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    access,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
                .map_err(failed)?;
                if hid {
                    return Ok(Self { file, usb: None });
                }
                let mut usb = WINUSB_INTERFACE_HANDLE::default();
                if let Err(e) = WinUsb_Initialize(file, &mut usb) {
                    _ = CloseHandle(file);
                    return Err(failed(e));
                }
                let deck = Self { file, usb: Some(usb) };
                WinUsb_SetPipePolicy(usb, PIPE_IN, PIPE_TRANSFER_TIMEOUT, 4, (&raw const TIMEOUT_MS).cast())
                    .map_err(failed)?;
                Ok(deck)
            }
        }

        /// Blocks until the next report. `Ok(None)` is a timeout, an error means the deck is gone.
        pub fn read(&self) -> windows::core::Result<Option<RawPad>> {
            let Some(usb) = self.usb else { return self.read_hid() };
            let mut buffer = [0u8; 64];
            let mut n = 0;
            match unsafe { WinUsb_ReadPipe(usb, PIPE_IN, Some(&mut buffer), Some(&mut n), None) } {
                Ok(()) => Ok(if n as usize >= REPORT { decode(&buffer) } else { None }),
                Err(e) if e.code() == ERROR_SEM_TIMEOUT.to_hresult() => Ok(None),
                Err(e) => Err(e),
            }
        }

        fn read_hid(&self) -> windows::core::Result<Option<RawPad>> {
            // One outstanding read per handle, so the file itself can signal completion.
            let mut op = OVERLAPPED::default();
            let mut buffer = [0u8; REPORT + 1];
            let mut n = 0;
            unsafe {
                if let Err(e) = ReadFile(self.file, Some(&mut buffer), Some(&mut n), Some(&mut op)) {
                    if e.code() != ERROR_IO_PENDING.to_hresult() {
                        return Err(e);
                    }
                    if let Err(e) = GetOverlappedResultEx(self.file, &op, &mut n, TIMEOUT_MS, false) {
                        // Never drop the stack buffer while Windows could still be writing into it.
                        _ = CancelIoEx(self.file, Some(&op));
                        _ = GetOverlappedResult(self.file, &op, &mut n, true);
                        if e.code() == WIN32_ERROR(WAIT_TIMEOUT.0).to_hresult() {
                            return Ok(None);
                        }
                        return Err(e);
                    }
                }
            }
            Ok(super::decode_hid(&buffer[..n as usize]))
        }
    }

    impl Drop for Deck {
        fn drop(&mut self) {
            unsafe {
                if let Some(usb) = self.usb {
                    _ = WinUsb_Free(usb);
                }
                _ = CloseHandle(self.file);
            }
        }
    }

    fn find(interface: &GUID) -> Option<String> {
        let mut len = 0;
        let mut list;
        unsafe {
            if CM_Get_Device_Interface_List_SizeW(
                &mut len,
                interface,
                PCWSTR::null(),
                CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
            ) != CR_SUCCESS
                || len < 2
            {
                return None;
            }
            list = vec![0u16; len as usize];
            if CM_Get_Device_Interface_ListW(interface, PCWSTR::null(), &mut list, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
                != CR_SUCCESS
            {
                return None;
            }
        }
        list.split(|c| *c == 0).map(String::from_utf16_lossy).find(|p| p.to_ascii_lowercase().contains(TURNTABLE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a connected PS3 turntable"]
    fn live_ps3_reports_reach_the_game() {
        let input = crate::InputSystem::new(crate::InputConfig::default());
        std::thread::sleep(std::time::Duration::from_millis(2200));
        let state = input.snapshot();
        println!("{state:?}");
        assert_ne!(state.connected & (1 << crate::PS3_SLOT), 0);
        if state.active == Some(crate::PS3_SLOT) {
            assert!(state.poll_hz > 0.0);
        }
    }

    /// Read from a real deck with nothing touched.
    const REST: [u8; REPORT] =
        [0, 0, 8, 0x80, 0x80, 0x80, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0, 0x18, 2, 0, 2, 0, 2];

    fn with(edit: impl Fn(&mut [u8; REPORT])) -> RawPad {
        let mut r = REST;
        edit(&mut r);
        decode(&r).unwrap()
    }

    #[test]
    fn wireless_hid_preserves_buttons_and_small_platter_steps() {
        let mut hid = [0; REPORT + 1];
        hid[1..].copy_from_slice(&REST);
        hid[1] = 2;
        hid[3] = 15;
        hid[7] = 129;
        let raw = decode_hid(&hid).unwrap();
        assert_eq!((raw.buttons, raw.platter), (0x1000, 1));
        assert_eq!(decode_hid(&hid[1..]), Some(raw));
        assert_eq!(decode_hid(&hid[..20]), None);
        hid[0] = 1;
        assert_eq!(decode_hid(&hid), None);
    }

    #[test]
    fn a_deck_at_rest_reads_as_rest() {
        let r = decode(&REST).unwrap();
        assert_eq!((r.buttons, r.platter), (0, 0));
        assert!((r.fader as f32 / 32768.0).abs() < 0.06, "{}", r.fader);
        assert_eq!(decode(&REST[..20]), None);
    }

    #[test]
    fn buttons_match_the_xbox_masks() {
        for (byte, bit, mask) in
            [(0, 2, 0x1000), (0, 4, 0x2000), (0, 1, 0x4000), (0, 8, 0x8000), (1, 1, 0x0020), (1, 2, 0x0010)]
        {
            assert_eq!(with(|r| r[byte] = bit).buttons, mask);
        }
        assert_eq!(with(|r| r[0] = 3).buttons, 0x5000);
        let hats: Vec<u16> = (0..=8).map(|h| with(|r| r[2] = h).buttons).collect();
        assert_eq!(hats, [1, 9, 8, 10, 2, 6, 4, 5, 0]);
        assert_eq!(with(|r| r[2] = 15).buttons, 0);
    }

    #[test]
    fn the_platter_keeps_single_steps_on_either_side() {
        for side in [5, 6] {
            for v in [-12i16, -1, 1, 9] {
                assert_eq!(with(|r| r[side] = (128 + v) as u8).platter, v);
            }
        }
    }

    #[test]
    fn the_fader_and_dial_span_the_whole_range() {
        let at = |v: u16| with(|r| [r[21], r[22]] = v.to_le_bytes()).fader;
        assert_eq!((at(0), at(512)), (-32768, 0));
        assert!(at(1023) > 32600);
        assert_eq!(with(|r| [r[19], r[20]] = 0u16.to_le_bytes()).effects, -32768);
    }
}
