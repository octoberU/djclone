use crate::fetch::File;
use anyhow::Context;
use djc_platform::Tool;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const LIST: &str = include_str!("../../tools.json");
pub const STEMS: &str = "UVR_CLI.exe";
/// The downloaded Python is complete in its folder. One that was set up by hand is a virtual environment.
pub const PYTHON: [&str; 2] = ["mapper-env/python.exe", "mapper-env/Scripts/python.exe"];
/// In the folder of Python.
pub const PACKAGES: &str = "Lib/site-packages";
/// Its entry in Windows' list of apps.
const APP: &str = "{744FA7A0-2DC3-4C20-96A6-211B09B8E5DC}_is1";

/// The folder of an Ultimate Vocal Remover that the player already had.
pub fn other_stems() -> Option<PathBuf> {
    let (folder, version) = djc_platform::installed(APP)?;
    version.starts_with("6.").then_some(folder)
}

/// Unpacks an archive into a folder.
pub fn unpack(from: &Path, f: &File, to: &Path, _: &Path) -> anyhow::Result<Command> {
    // Part of Windows since 2018. Reads zip files too.
    let windows = PathBuf::from(std::env::var_os("SystemRoot").context("Windows was not found")?);
    let mut c = Command::new(windows.join("System32").join("tar.exe"));
    c.arg("-xf").arg(from).arg("-C").arg(to).arg(format!("--strip-components={}", f.strip)).args(&f.inner);
    Ok(c)
}

pub fn install_stems(files: &[PathBuf], folder: &Path) -> anyhow::Result<Command> {
    // It finds its other files next to it.
    let mut c = Command::new(&files[0]);
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/NOICONS", "/TASKS="]);
    c.arg(format!("/DIR={}", folder.display()));
    Ok(c)
}

/// What there is to do before the folder is deleted.
pub fn uninstall_stems(folder: &Path) -> anyhow::Result<()> {
    let uninstall = folder.join("unins000.exe");
    if uninstall.is_file() {
        // Also takes it out of Windows' list of apps. It works in a second process, which deletes this file at the end.
        let mut tool = Tool::start(Command::new(&uninstall).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]))?;
        let start = Instant::now();
        while uninstall.exists() && start.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(200));
        }
        _ = tool.child.try_wait();
    }
    Ok(())
}
