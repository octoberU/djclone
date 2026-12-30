//! Devices in `/dev/input`. What can be read without opening them comes from `/sys`, since opening wakes them up.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

// From linux/input-event-codes.h.
pub const BTN_SOUTH: u16 = 0x130;
pub const BTN_EAST: u16 = 0x131;
pub const BTN_NORTH: u16 = 0x133;
pub const BTN_WEST: u16 = 0x134;
pub const BTN_TL: u16 = 0x136;
pub const BTN_TR: u16 = 0x137;
pub const BTN_SELECT: u16 = 0x13a;
pub const BTN_START: u16 = 0x13b;
pub const BTN_THUMBL: u16 = 0x13d;
pub const BTN_THUMBR: u16 = 0x13e;
pub const BTN_DPAD_UP: u16 = 0x220;
pub const BTN_TRIGGER_HAPPY1: u16 = 0x2c0;
pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_Z: u16 = 2;
pub const ABS_RX: u16 = 3;
pub const ABS_RY: u16 = 4;
pub const ABS_RZ: u16 = 5;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const KEYS: usize = 0x300;
const AXES: usize = 0x40;

/// A device that may not have been opened yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Such as `event7`.
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    keys: Vec<u64>,
}

impl Found {
    pub fn has_key(&self, code: u16) -> bool {
        bit(&self.keys, code)
    }
}

fn bit(words: &[u64], code: u16) -> bool {
    words.get(code as usize / 64).is_some_and(|w| w >> (code % 64) & 1 != 0)
}

/// Every device that is there now, in the order they were plugged in.
pub fn devices() -> Vec<Found> {
    let all = fs::read_dir("/sys/class/input").into_iter().flatten().flatten();
    let mut found: Vec<_> = all
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let number: u32 = name.strip_prefix("event")?.parse().ok()?;
            let read = |file: &str| fs::read_to_string(e.path().join("device").join(file)).ok();
            let id = |file: &str| u16::from_str_radix(read(file)?.trim(), 16).ok();
            let (vendor, product, version) = (id("id/vendor")?, id("id/product")?, id("id/version")?);
            Some((number, Found { name, vendor, product, version, keys: words(&read("capabilities/key")?) }))
        })
        .collect();
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|f| f.1).collect()
}

/// The kernel writes a set of bits as words in hexadecimal, the highest one first.
fn words(text: &str) -> Vec<u64> {
    text.split_whitespace().rev().map(|w| u64::from_str_radix(w, 16).unwrap_or(0)).collect()
}

/// An open device, and what is pressed on it.
pub struct Device {
    file: File,
    keys: [u64; KEYS / 64],
    axes: [i32; AXES],
    /// Goes up with every report.
    pub reports: u32,
    /// Events were lost, and what follows until the next report is no use.
    lost: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Axis {
    value: i32,
    min: i32,
    max: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

impl Axis {
    /// Without the filter. So far it has held back small changes, also the first one to `rest`, where a platter that is
    /// not touched is. It would seem to turn. The driver has `~0` as the middle of the axes for up and down.
    fn exact(self, rest: i32) -> Self {
        let near = self.fuzz > 0 && (self.value - rest).abs() <= self.fuzz;
        Self { value: if near { rest } else { self.value }, fuzz: 0, flat: 0, ..self }
    }
}

/// `_IOC` from linux/ioctl.h for the letter of input devices.
fn request(write: bool, number: u32, size: usize) -> libc::Ioctl {
    ((if write { 1u32 } else { 2 }) << 30 | (size as u32) << 16 | (b'E' as u32) << 8 | number) as libc::Ioctl
}

impl Device {
    /// `exact` turns off the kernel's filter for noisy sticks, which would hide small steps of a platter.
    pub fn open(name: &str, exact: bool) -> io::Result<Self> {
        let path = PathBuf::from("/dev/input").join(name);
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        let mut device = Self { file, keys: [0; _], axes: [0; _], reports: 0, lost: false };
        if exact {
            for code in [ABS_X, ABS_Y, ABS_RX, ABS_RY] {
                if let Some(axis) = device.axis(code)
                    && (axis.fuzz, axis.flat) != (0, 0)
                {
                    let axis = axis.exact(if matches!(code, ABS_Y | ABS_RY) { -1 } else { 0 });
                    // EVIOCSABS
                    let done = unsafe {
                        libc::ioctl(device.fd(), request(true, 0xc0 + code as u32, size_of::<Axis>()), &axis)
                    };
                    if done < 0 {
                        log::warn!("{name}: small steps may be missing: {}", io::Error::last_os_error());
                    }
                }
            }
        }
        device.look()?;
        Ok(device)
    }

    fn fd(&self) -> i32 {
        self.file.as_raw_fd()
    }

    fn axis(&self, code: u16) -> Option<Axis> {
        let mut axis = Axis::default();
        // EVIOCGABS
        let done = unsafe { libc::ioctl(self.fd(), request(false, 0x40 + code as u32, size_of::<Axis>()), &mut axis) };
        (done >= 0).then_some(axis)
    }

    /// Asks for the state of everything. After that, events are enough.
    fn look(&mut self) -> io::Result<()> {
        let size = size_of_val(&self.keys);
        // EVIOCGKEY
        if unsafe { libc::ioctl(self.fd(), request(false, 0x18, size), self.keys.as_mut_ptr()) } < 0 {
            return Err(io::Error::last_os_error());
        }
        for code in [ABS_X, ABS_Y, ABS_Z, ABS_RX, ABS_RY, ABS_RZ, ABS_HAT0X, ABS_HAT0Y] {
            self.axes[code as usize] = self.axis(code).unwrap_or_default().value;
        }
        self.reports = self.reports.wrapping_add(1);
        Ok(())
    }

    /// Takes in what has happened. An error means that it was unplugged.
    pub fn update(&mut self) -> io::Result<()> {
        const SIZE: usize = size_of::<libc::input_event>();
        let mut bytes = [0u8; SIZE * 64];
        loop {
            let n = match self.file.read(&mut bytes) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            for event in bytes[..n].as_chunks::<SIZE>().0 {
                // SAFETY: the kernel only writes whole events, and every value is valid for them.
                let event = unsafe { event.as_ptr().cast::<libc::input_event>().read_unaligned() };
                self.event(event.type_, event.code, event.value)?;
            }
            if n < bytes.len() {
                return Ok(());
            }
        }
    }

    fn event(&mut self, kind: u16, code: u16, value: i32) -> io::Result<()> {
        match (kind, code) {
            (EV_SYN, SYN_DROPPED) => self.lost = true,
            (EV_SYN, SYN_REPORT) if std::mem::take(&mut self.lost) => self.look()?,
            (EV_SYN, SYN_REPORT) => self.reports = self.reports.wrapping_add(1),
            _ if self.lost => {}
            (EV_KEY, _) if (code as usize) < KEYS => {
                let (word, mask) = (&mut self.keys[code as usize / 64], 1 << (code % 64));
                if value != 0 { *word |= mask } else { *word &= !mask }
            }
            (EV_ABS, _) if (code as usize) < AXES => self.axes[code as usize] = value,
            _ => {}
        }
        Ok(())
    }

    /// Waits for up to that many milliseconds for something to happen.
    pub fn wait(&self, ms: i32) -> io::Result<bool> {
        wait(self.fd(), ms)
    }

    pub fn key(&self, code: u16) -> bool {
        bit(&self.keys, code)
    }

    pub fn abs(&self, code: u16) -> i32 {
        self.axes[code as usize]
    }
}

pub fn wait(fd: i32, ms: i32) -> io::Result<bool> {
    let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    match unsafe { libc::poll(&mut poll, 1, ms) } {
        0 => Ok(false),
        // The read tells what is wrong if it was unplugged.
        n if n > 0 => Ok(true),
        _ => {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_platter_stands_still_before_its_first_step() {
        let read = |value, fuzz, rest| Axis { value, fuzz, flat: 128, ..Default::default() }.exact(rest).value;
        // Nothing was reported yet, or only less than the filter lets through.
        assert_eq!((read(0, 16, -1), read(-1, 16, -1), read(9, 16, 0)), (-1, -1, 0));
        // The crossfader is far from the middle, and an axis without a filter was right all the time.
        assert_eq!((read(-32768, 16, -1), read(2, 0, -1), read(128, 0, 0)), (-32768, 2, 128));
    }

    #[test]
    fn capabilities_are_read_from_the_highest_word_down() {
        let keys = words("7fff000000000000 0 100000000 0 0\n");
        assert!(bit(&keys, 64 * 2 + 32) && bit(&keys, 64 * 4 + 48));
        assert!(!bit(&keys, 0) && !bit(&keys, 64 * 9));
    }

    #[test]
    fn requests_match_the_kernel_headers() {
        // EVIOCGABS(0), EVIOCSABS(0), EVIOCGKEY(96)
        let all = [request(false, 0x40, 24), request(true, 0xc0, 24), request(false, 0x18, 96)];
        assert_eq!(all.map(|r| r as u32), [0x80184540, 0x401845c0, 0x80604518]);
    }
}
