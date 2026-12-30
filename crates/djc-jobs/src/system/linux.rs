use crate::fetch::File;
use anyhow::ensure;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const LIST: &str = include_str!("../../tools-linux.json");
pub const STEMS: &str = "UVR_CLI";
/// Downloaded, or a virtual environment that was set up by hand.
pub const PYTHON: [&str; 2] = ["mapper-env/bin/python3", "mapper-env/bin/python"];
/// In the folder of Python.
pub const PACKAGES: &str = "lib/python3.10/site-packages";
/// tar cannot read zip files, and not everybody has `unzip`. But there is always the Python that was unpacked first.
const UNZIP: &str = r"
import os, sys, zipfile
name, to, strip, inner = sys.argv[1:]
with zipfile.ZipFile(name) as archive:
    for entry in archive.infolist():
        if entry.is_dir() or not entry.filename.startswith(inner):
            continue
        entry.filename = '/'.join(entry.filename.split('/')[int(strip):])
        path = archive.extract(entry, to)
        if entry.external_attr >> 16 & 0o100:
            os.chmod(path, 0o755)
";

/// The folder of an Ultimate Vocal Remover that the player already had. This is where its own script puts it.
pub fn other_stems() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join("UVR6"))
}

/// Unpacks an archive into a folder. `root` has the Python that was unpacked before.
pub fn unpack(from: &Path, f: &File, to: &Path, root: &Path) -> anyhow::Result<Command> {
    if f.name.ends_with(".tar.gz") {
        let mut c = Command::new("tar");
        c.arg("-xzf").arg(from).arg("-C").arg(to).arg(format!("--strip-components={}", f.strip)).args(&f.inner);
        return Ok(c);
    }
    let mut c = Command::new(root.join(PYTHON[0]));
    c.args(["-I", "-c", UNZIP]).arg(from).arg(to).arg(f.strip.to_string());
    c.arg(f.inner.as_ref().map(|i| format!("{i}/")).unwrap_or_default());
    Ok(c)
}

/// The archive is in several files, because GitHub does not take larger ones.
pub fn install_stems(files: &[PathBuf], folder: &Path) -> anyhow::Result<Command> {
    let found = Command::new("xz").arg("--version").output();
    ensure!(found.is_ok(), "The program xz is missing. Install the package xz or xz-utils");
    std::fs::create_dir_all(folder)?;
    let mut c = Command::new("sh");
    c.args(["-c", r#"to=$1; shift; cat -- "$@" | tar -xJf - -C "$to" --strip-components=1"#, "sh"]);
    c.arg(folder).args(files);
    Ok(c)
}

/// What there is to do before the folder is deleted.
pub fn uninstall_stems(_: &Path) -> anyhow::Result<()> {
    Ok(())
}
