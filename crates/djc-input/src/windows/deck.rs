//! The turntable in PS3 mode, over WinUSB or as a HID gamepad.

use crate::RawPad;
use crate::ps3::{OpenError, REPORT, decode, decode_hid};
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
            c if c == ERROR_ACCESS_DENIED.to_hresult() || c == ERROR_SHARING_VIOLATION.to_hresult() => OpenError::Busy,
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
        Ok(decode_hid(&buffer[..n as usize]))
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
        if CM_Get_Device_Interface_List_SizeW(&mut len, interface, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
            != CR_SUCCESS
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
