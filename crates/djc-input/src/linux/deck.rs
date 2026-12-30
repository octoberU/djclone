//! The turntable in PS3 mode, as the HID device it is, or as the kernel's driver translates it.

use super::evdev::{self, *};
use crate::RawPad;
use crate::ps3::{OpenError, REPORT, decode_hid};
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::path::PathBuf;

/// USB ids of the PS3 DJ Hero turntable.
pub const TURNTABLE: (u16, u16) = (0x12ba, 0x0140);
/// So the thread notices when it should stop.
const TIMEOUT_MS: i32 = 200;

pub enum Deck {
    Hid(File),
    Kernel(Box<RefCell<Device>>),
}

impl Deck {
    pub fn open() -> Result<Self, OpenError> {
        let error = match find().map(File::open) {
            Some(Ok(file)) => return Ok(Self::Hid(file)),
            Some(Err(e)) if e.kind() == io::ErrorKind::PermissionDenied => OpenError::Denied,
            Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => return Err(OpenError::Failed(e.to_string())),
            _ => OpenError::Missing,
        };
        // Gamepads can be read without extra rights. The driver has known this deck since 2026.
        let known = |f: &Found| (f.vendor, f.product) == TURNTABLE && f.has_key(BTN_TRIGGER_HAPPY1);
        let device = devices().iter().find(|f| known(f)).and_then(|f| Device::open(&f.name, true).ok());
        device.map(|d| Self::Kernel(Box::new(RefCell::new(d)))).ok_or(error)
    }

    /// Blocks until the next report. `Ok(None)` is a timeout, an error means the deck is gone.
    pub fn read(&self) -> io::Result<Option<RawPad>> {
        match self {
            Self::Hid(file) => {
                if !evdev::wait(file.as_raw_fd(), TIMEOUT_MS)? {
                    return Ok(None);
                }
                let mut report = [0; REPORT + 1];
                let n = { file }.read(&mut report)?;
                Ok(decode_hid(&report[..n]))
            }
            Self::Kernel(device) => {
                let mut device = device.borrow_mut();
                // The driver only tells what has changed. So the state is also passed on when nothing does, which covers
                // the time before the first change, and changes that came too fast.
                if device.wait(TIMEOUT_MS)? {
                    device.update()?;
                }
                Ok(Some(translate(&device)))
            }
        }
    }
}

fn find() -> Option<PathBuf> {
    let id = format!(":0000{:04X}:0000{:04X}", TURNTABLE.0, TURNTABLE.1);
    let all = fs::read_dir("/sys/class/hidraw").ok()?.flatten();
    let deck = all.filter(|e| {
        let about = fs::read_to_string(e.path().join("device/uevent")).unwrap_or_default();
        about.lines().any(|l| l.starts_with("HID_ID=") && l.to_uppercase().ends_with(&id))
    });
    deck.map(|e| PathBuf::from("/dev").join(e.file_name())).next()
}

/// From the names in the kernel's hid-sony.c, in the units of `ps3::decode`.
fn translate(d: &Device) -> RawPad {
    let hat = (d.abs(ABS_HAT0X), d.abs(ABS_HAT0Y));
    let buttons = [
        (0x0001, hat.1 < 0),
        (0x0002, hat.1 > 0),
        (0x0004, hat.0 < 0),
        (0x0008, hat.0 > 0),
        (0x0010, d.key(BTN_START)),
        (0x0020, d.key(BTN_SELECT)),
        (0x1000, d.key(BTN_SOUTH)),
        (0x2000, d.key(BTN_EAST)),
        (0x4000, d.key(BTN_WEST)),
        (0x8000, d.key(BTN_NORTH)),
    ];
    let table = |code| (d.abs(code) - 128) as i16;
    let ten_bits = |code| ((d.abs(code) & 0x3ff) - 512) as i16 * 64;
    RawPad {
        packet: 0,
        buttons: buttons.iter().filter(|b| b.1).fold(0, |all, b| all | b.0),
        platter: if table(ABS_X) != 0 { table(ABS_X) } else { table(ABS_Y) },
        effects: ten_bits(ABS_RY),
        fader: ten_bits(ABS_RX),
    }
}
