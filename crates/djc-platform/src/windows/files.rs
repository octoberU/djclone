use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// What players call the place that deleted files go to.
pub const BIN: &str = "Recycle Bin";
/// The error for a file that another program has open.
const IN_USE: i32 = 32;

/// Folder for what this user's programs keep on this computer.
pub fn local_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

/// Contents of a file in the system's font folder.
pub fn font(name: &str) -> Option<Vec<u8>> {
    let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:/Windows".into()));
    std::fs::read(windows.join("Fonts").join(name)).ok()
}

/// Opens a file, and creates it if necessary. While it is open, nobody else can open it `alone`, and nobody at all if
/// this was `alone` itself.
pub fn lock_file(path: &Path, alone: bool) -> io::Result<File> {
    const SHARE_READ_WRITE: u32 = 3;
    let mut how = OpenOptions::new();
    how.read(true).write(true).create(true).truncate(false).share_mode(if alone { 0 } else { SHARE_READ_WRITE });
    how.open(path)
}

/// Allows to start a file. Windows goes by the name.
pub fn allow_start(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Whether it may work in a moment. Virus scanners hold on to new files for a while.
pub fn busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(IN_USE)
}
