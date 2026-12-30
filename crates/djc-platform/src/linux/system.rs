//! What the computer has: graphics chips, free space, checksums.

use crate::Chip;
use ring::digest;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Folders of the graphics cards, such as `/sys/class/drm/card0`.
fn cards() -> Vec<PathBuf> {
    let all = fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().map(|e| e.path());
    // Their connectors are next to them, such as `card0-HDMI-A-1`.
    let number = |p: &PathBuf| p.file_name()?.to_str()?.strip_prefix("card")?.parse::<u32>().ok();
    let mut cards: Vec<_> = all.filter(|p| number(p).is_some()).collect();
    cards.sort_by_key(number);
    cards
}

/// Vendor and device of a card. Virtual ones have none.
fn ids(card: &Path) -> Option<(u32, u32)> {
    let read = |name| {
        let text = fs::read_to_string(card.join("device").join(name)).ok()?;
        u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
    };
    Some((read("vendor")?, read("device")?))
}

/// Every graphics chip.
pub fn graphics_chips() -> Vec<Chip> {
    let places = ["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"];
    let known = places.iter().find_map(|p| fs::read(p).ok()).unwrap_or_default();
    let known = String::from_utf8_lossy(&known);
    cards()
        .iter()
        .filter_map(|card| ids(card))
        .map(|(vendor, device)| Chip {
            name: name(&known, vendor, device).unwrap_or_else(|| format!("{vendor:04x}:{device:04x}")),
            vendor,
        })
        .collect()
}

/// Looks up a device in the list that `lspci` uses: vendors, and their devices below them after a tab.
fn name(list: &str, vendor: u32, device: u32) -> Option<String> {
    let mut lines = list.lines().skip_while(|l| !l.starts_with(&format!("{vendor:04x} ")));
    lines.next()?;
    let devices = lines.take_while(|l| l.starts_with(['\t', '#']));
    let start = format!("\t{device:04x} ");
    let full = devices.filter_map(|l| l.strip_prefix(&start)).next()?.trim();
    // Such as `GB203 [GeForce RTX 5080]`.
    let product = full.split_once('[').and_then(|(_, p)| p.strip_suffix(']'));
    Some(product.unwrap_or(full).into())
}

/// Vendor and device of the graphics card that the monitors are connected to. `None` if several cards have one, since
/// a program cannot ask which of them shows its window.
pub fn display_adapter(_window: isize) -> Option<(u32, u32)> {
    let mut with_monitor = cards().into_iter().filter(|card| {
        let connectors = fs::read_dir(card).into_iter().flatten().flatten();
        connectors
            .map(|c| c.path().join("status"))
            .any(|s| fs::read_to_string(s).is_ok_and(|s| s.trim() == "connected"))
    });
    let card = with_monitor.next()?;
    if with_monitor.next().is_some() { None } else { ids(&card) }
}

/// Bytes that can still be written to the drive of a folder. The folder has to exist.
pub fn free_space(folder: &Path) -> Option<u64> {
    let folder = CString::new(folder.as_os_str().as_bytes()).ok()?;
    unsafe {
        let mut drive: libc::statvfs = std::mem::zeroed();
        let known = libc::statvfs(folder.as_ptr(), &mut drive) == 0;
        known.then(|| drive.f_bavail as u64 * drive.f_frsize as u64)
    }
}

/// For long work that must not disturb the game: the thread gets the processor and the disk last.
pub fn calm_thread() {
    // From linux/ioprio.h.
    const WHO_PROCESS: libc::c_long = 1;
    const CLASS_IDLE: libc::c_long = 3 << 13;
    unsafe {
        // For this thread only: Linux keeps this for each thread, whatever the name says.
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::syscall(libc::SYS_ioprio_set, WHO_PROCESS, 0 as libc::c_long, CLASS_IDLE);
    }
}

pub struct Sha256(digest::Context);

impl Sha256 {
    pub fn new() -> io::Result<Self> {
        Ok(Self(digest::Context::new(&digest::SHA256)))
    }

    pub fn add(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.update(bytes);
        Ok(())
    }

    /// In lower-case hexadecimal.
    pub fn finish(self) -> io::Result<String> {
        Ok(self.0.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn devices_are_found_by_their_vendor() {
        let list = "# comment\n1002  Advanced Micro Devices\n\t2c02  Wrong one\n10de  NVIDIA Corporation\n\
                    \t2c02  GB203 [GeForce RTX 5080]\n\t\t1043 0001  Board\n\t2c03  Plain\n8086  Intel\n\t2c04  Other\n";
        assert_eq!(name(list, 0x10de, 0x2c02).unwrap(), "GeForce RTX 5080");
        assert_eq!(name(list, 0x10de, 0x2c03).unwrap(), "Plain");
        assert_eq!(name(list, 0x10de, 0x2c04), None);
        assert_eq!(name(list, 0x1234, 0x2c02), None);
    }
}
