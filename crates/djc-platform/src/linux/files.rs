use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// What players call the place that deleted files go to.
pub const BIN: &str = "trash";

/// A folder that the user chose with a variable, or the usual one in their home.
fn home(variable: &str, usual: &str) -> Option<PathBuf> {
    // The rules for these variables say that relative paths do not count.
    let chosen = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    chosen.or_else(|| Some(std::env::home_dir().filter(|p| p.is_absolute())?.join(usual)))
}

/// Folder for what this user's programs keep on this computer.
pub fn local_data() -> Option<PathBuf> {
    home("XDG_DATA_HOME", ".local/share")
}

/// Contents of a font file of the system, or without an ending, what fontconfig has for such a pattern.
pub fn font(name: &str) -> Option<Vec<u8>> {
    if name.contains('.') {
        return std::fs::read(fonts().get(&name.to_lowercase())?).ok();
    }
    let found = Command::new("fc-match").args(["-f", "%{file}", name]).output().ok()?;
    std::fs::read(String::from_utf8(found.stdout).ok()?).ok()
}

/// All font files by name, in lower case, since packages do not agree on that.
fn fonts() -> &'static HashMap<String, PathBuf> {
    static FONTS: OnceLock<HashMap<String, PathBuf>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let own = [local_data().map(|d| d.join("fonts")), std::env::home_dir().map(|h| h.join(".fonts"))];
        let all = ["/usr/share/fonts", "/usr/local/share/fonts", "/run/host/fonts"].map(PathBuf::from);
        let mut fonts = HashMap::new();
        own.into_iter().flatten().chain(all).for_each(|folder| list(&folder, 5, &mut fonts));
        fonts
    })
}

/// The first one with a name wins.
fn list(folder: &Path, deep: u32, fonts: &mut HashMap<String, PathBuf>) {
    let mut inside: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    inside.sort();
    for path in inside {
        if path.is_dir() {
            if deep > 0 {
                list(&path, deep - 1, fonts);
            }
        } else if let Some(name) = path.file_name() {
            fonts.entry(name.to_string_lossy().to_lowercase()).or_insert(path);
        }
    }
}

/// Opens a file, and creates it if necessary. While it is open, nobody else can open it `alone`, and nobody at all if
/// this was `alone` itself.
pub fn lock_file(path: &Path, alone: bool) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    let how = if alone { libc::LOCK_EX } else { libc::LOCK_SH };
    match unsafe { libc::flock(file.as_raw_fd(), how | libc::LOCK_NB) } {
        0 => Ok(file),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Allows to start a file, for everyone who may read it.
pub fn allow_start(path: &Path) -> io::Result<()> {
    let mut rights = path.metadata()?.permissions();
    rights.set_mode(rights.mode() | (rights.mode() & 0o444) >> 2);
    std::fs::set_permissions(path, rights)
}

/// Whether it may work in a moment. Open files can be moved and deleted here, and other errors stay.
pub fn busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::ResourceBusy
}
