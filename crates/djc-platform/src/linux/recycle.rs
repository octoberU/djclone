//! The trash as all desktops share it: https://specifications.freedesktop.org/trash-spec/latest/

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;

pub fn recycle(path: &Path) -> Result<(), String> {
    let home = super::local_data().ok_or("there is no home folder")?;
    put(path, &home.join("Trash")).map_err(|e| e.to_string())
}

fn put(path: &Path, home: &Path) -> io::Result<()> {
    let path = std::path::absolute(path)?;
    let name = path.file_name().ok_or_else(|| io::Error::other("this has no name"))?;
    let drive = fs::symlink_metadata(&path)?.dev();
    folder(home)?;
    // Files can only be moved within a drive, so others have a trash of their own.
    let (trash, noted) = if fs::metadata(home)?.dev() == drive {
        (home.to_path_buf(), path.clone())
    } else {
        let top = path.ancestors().skip(1).take_while(|p| fs::metadata(p).is_ok_and(|m| m.dev() == drive)).last();
        let top = top.ok_or_else(|| io::Error::other("this cannot be moved"))?;
        let trash = top.join(format!(".Trash-{}", unsafe { libc::getuid() }));
        folder(&trash)?;
        (trash, path.strip_prefix(top).expect("one of its ancestors").to_path_buf())
    };
    let (files, info) = (trash.join("files"), trash.join("info"));
    folder(&files)?;
    folder(&info)?;
    for n in 1.. {
        let mut free = OsString::from(name);
        if n > 1 {
            free.push(format!(".{n}"));
        }
        let mut note = free.clone();
        note.push(".trashinfo");
        let note = info.join(note);
        // Making the note is what claims the name.
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&note) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let to = files.join(&free);
        let moved = if fs::symlink_metadata(&to).is_ok() {
            // Something without a note.
            Err(io::ErrorKind::AlreadyExists.into())
        } else {
            write!(file, "[Trash Info]\nPath={}\nDeletionDate={}\n", escaped(&noted), now())
                .and_then(|()| fs::rename(&path, &to))
        };
        match moved {
            Ok(()) => return Ok(()),
            Err(e) => {
                _ = fs::remove_file(&note);
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    unreachable!()
}

/// Only for this user.
fn folder(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// As in a web address.
fn escaped(path: &Path) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|&b| if plain(b) { (b as char).into() } else { format!("%{b:02X}") })
        .collect()
}

/// Local date and time.
fn now() -> String {
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&libc::time(std::ptr::null_mut()), &mut t);
        let (year, month) = (t.tm_year + 1900, t.tm_mon + 1);
        format!("{year}-{month:02}-{:02}T{:02}:{:02}:{:02}", t.tm_mday, t.tm_hour, t.tm_min, t.tm_sec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djclone-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn deleted_folders_are_in_the_trash_with_a_note() {
        let dir = temp("trash");
        let trash = dir.join("data/Trash");
        for text in ["first", "second"] {
            let song = dir.join("My söng");
            fs::create_dir(&song).unwrap();
            fs::write(song.join("a"), text).unwrap();
            put(&song, &trash).unwrap();
            assert!(!song.exists());
        }
        assert_eq!(fs::read(trash.join("files/My söng/a")).unwrap(), b"first");
        assert_eq!(fs::read(trash.join("files/My söng.2/a")).unwrap(), b"second");
        let note = fs::read_to_string(trash.join("info/My söng.2.trashinfo")).unwrap();
        let lines: Vec<_> = note.lines().collect();
        assert_eq!(lines[0], "[Trash Info]");
        assert_eq!(lines[1], format!("Path={}/My%20s%C3%B6ng", dir.display()));
        let date = lines[2].strip_prefix("DeletionDate=").unwrap();
        assert!(date.len() == 19 && date.starts_with("20") && date.as_bytes()[10] == b'T', "{date}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_move_leaves_no_note() {
        let dir = temp("no-trash");
        assert!(put(&dir.join("missing"), &dir.join("Trash")).is_err());
        assert!(!dir.join("Trash").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
