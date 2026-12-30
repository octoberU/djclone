//! Puts a new version in the place of the old one.
//!
//! No system allows writing to a running program, but all of them allow renaming it. So the new files are unpacked next to the
//! game first, then the old ones are moved away and the new ones in. A list of these steps is on the disk before the
//! first one, and the program goes last: as long as the old program is the one that starts, it finds the list and
//! undoes the steps. Once the new program is in place, the update has happened, and the rest is cleaning up.

use crate::setup::patiently;
use anyhow::{Context, bail, ensure};
use djc_platform::{allow_start, lock_file};
use djc_song::Archive;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The top folder in the zip.
const TOP: &str = "DJ Clone/";
pub const PROGRAM: &str = if cfg!(windows) { "DJ Clone.exe" } else { "DJ Clone" };
/// What every program starts with.
const MARK: &[u8] = if cfg!(windows) { b"MZ" } else { b"\x7fELF" };
/// Allows to read the turntable in PS3 mode. The player has to install it.
#[cfg(target_os = "linux")]
pub const RULE: &str = "70-djclone-turntable.rules";
const FILES: &[&str] = &[
    PROGRAM,
    "Licenses.txt",
    "Read me.txt",
    "assets/sounds.bin",
    #[cfg(target_os = "linux")]
    RULE,
];
/// Everything in these folders belongs to the game. Not `assets` itself: players can put fonts and sounds there.
const FOLDERS: [&str; 1] = ["assets/art"];
/// Everything in these belongs to the player.
const PLAYERS: [&str; 5] = ["songs", "exports", "userdata", "external", "deleted"];

/// Where the update is prepared, in the folder of the game: moving files is only quick and safe on the same drive.
pub(super) const WORK: &str = "game-update";
const NEW: &str = "new";
const OLD: &str = "old";
const LIST: &str = "steps.json";

/// Limits for the zip, unpacked. A usual one has 20 files and 60 MB.
const MOST_FILES: usize = 5000;
const MOST_BYTES: u64 = 1_000_000_000;

/// Whether an update replaces this file, and takes it away if a new version no longer has it.
pub fn owns(name: &str) -> bool {
    FILES.contains(&name) || FOLDERS.iter().any(|f| Path::new(name).parent() == Some(Path::new(f)))
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Step {
    /// From the game to `old`.
    Out(String),
    /// From `new` to the game.
    In(String),
}

/// What an update does, in this order.
#[derive(Debug, Serialize, Deserialize)]
struct List {
    /// The new version.
    to: String,
    steps: Vec<Step>,
}

impl List {
    fn read(root: &Path) -> anyhow::Result<Option<Self>> {
        match std::fs::read(root.join(WORK).join(LIST)) {
            Ok(text) => Ok(Some(serde_json::from_slice(&text).context("The list of the update is damaged")?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Either all of it is on the disk afterwards, or nothing.
    fn write(&self, root: &Path) -> anyhow::Result<()> {
        let path = root.join(WORK).join(LIST);
        let temp = path.with_extension("tmp");
        write(&temp, &serde_json::to_vec(self)?)?;
        Ok(patiently(|| std::fs::rename(&temp, &path))?)
    }

    /// Whether the new file is in place. If the old one was not moved away yet, then that is what is there, even if
    /// a virus scanner took the new one.
    fn placed(&self, root: &Path, name: &str) -> bool {
        let work = root.join(WORK);
        let replaces = self.steps.iter().any(|s| matches!(s, Step::Out(n) if n == name));
        root.join(name).exists()
            && !work.join(NEW).join(name).exists()
            && (!replaces || work.join(OLD).join(name).exists())
    }
}

/// Whether two names are the same file. Windows does not tell upper from lower case.
fn same(a: &str, b: &str) -> bool {
    if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
}

/// How far an update is that was found on the disk.
#[derive(Debug, PartialEq)]
pub(super) enum Found {
    Nothing,
    /// Stopped before the new program was in place. The steps have to be undone.
    Half,
    /// The new version is in place.
    Done {
        to: String,
    },
}

pub(super) fn found(root: &Path) -> anyhow::Result<Found> {
    Ok(match List::read(root)? {
        None => Found::Nothing,
        Some(list) if list.placed(root, PROGRAM) => Found::Done { to: list.to },
        Some(_) => Found::Half,
    })
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    // A list of steps must not be older than the files it is about.
    file.sync_all()
}

fn rename(from: &Path, to: &Path) -> anyhow::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    patiently(|| std::fs::rename(from, to)).with_context(|| format!("{} could not be moved", from.display()))
}

/// Whether a path from the zip is one the game may write to. Strict, as Windows has many ways to write the same path.
fn allowed(name: &str) -> bool {
    let plain = |part: &str| {
        let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT"));
        let edge = |c: Option<char>| c.is_none_or(|c| c == ' ' || c == '.');
        // No `~`, which is in the short names of other files.
        part.chars().all(|c| c.is_ascii_alphanumeric() || " .-_()+".contains(c))
            && !edge(part.chars().next())
            && !edge(part.chars().last())
            && !device
    };
    let first = name.split('/').next().unwrap_or_default();
    name.len() < 150
        && name.split('/').all(plain)
        && !PLAYERS.iter().chain([&WORK]).any(|p| p.eq_ignore_ascii_case(first))
}

/// Unpacks the zip to `new`, and returns the names of the files. `hear` gets how much is done, and can stop it.
pub(super) fn unpack(
    root: &Path,
    zip: &Path,
    hear: &mut dyn FnMut(f32) -> anyhow::Result<()>,
) -> anyhow::Result<Vec<String>> {
    ensure!(List::read(root)?.is_none(), "An older update is not finished. Start the game again first");
    remove_folders(root)?;
    let new = root.join(WORK).join(NEW);
    let archive = Archive::open(zip)?;
    let count = archive.names().count();
    ensure!(count <= MOST_FILES, "The update has too many files");
    let mut left = MOST_BYTES;
    let mut names = vec![];
    for (i, full) in archive.names().enumerate() {
        hear(i as f32 / count as f32)?;
        let name = full.strip_prefix(TOP).filter(|n| allowed(n));
        let name = name.with_context(|| format!("The update has an unexpected file: {full:?}"))?;
        let bytes = archive.read_up_to(full, left)?;
        left -= bytes.len() as u64;
        ensure!(name != PROGRAM || bytes.starts_with(MARK), "{PROGRAM} in the update is not a program");
        let to = new.join(name);
        std::fs::create_dir_all(to.parent().context("no folder")?)?;
        write(&to, &bytes).with_context(|| format!("{} could not be saved", to.display()))?;
        if name == PROGRAM {
            allow_start(&to)?;
        }
        names.push(name.to_string());
    }
    for needed in [PROGRAM, djc_audio::Pack::FILE] {
        ensure!(names.iter().any(|n| n == needed), "{needed} is missing in the update");
    }
    Ok(names)
}

/// The steps from the files that are there to those in `new`.
fn plan(root: &Path, new: &[String]) -> anyhow::Result<Vec<Step>> {
    let is_new = |name: &str| new.iter().any(|n| same(n, name));
    let mut old: Vec<String> = FILES.iter().filter(|f| !is_new(f)).map(|f| f.to_string()).collect();
    for folder in FOLDERS {
        let Ok(entries) = std::fs::read_dir(root.join(folder)) else { continue };
        for e in entries {
            let e = e?;
            let name = e.file_name().into_string().ok().map(|n| format!("{folder}/{n}"));
            old.extend(name.filter(|n| e.path().is_file() && !is_new(n)));
        }
    }
    let mut steps: Vec<Step> = old.into_iter().filter(|n| root.join(n).exists()).map(Step::Out).collect();
    // The program goes last.
    let (program, others): (Vec<&String>, Vec<_>) = new.iter().partition(|n| *n == PROGRAM);
    for name in others.into_iter().chain(program) {
        let there = root.join(name);
        ensure!(!there.is_dir(), "{} is in the way", there.display());
        if there.exists() {
            steps.push(Step::Out(name.clone()));
        }
        steps.push(Step::In(name.clone()));
    }
    Ok(steps)
}

/// Replaces the game in `root` with the unpacked files. If that fails, the old files are back in their places.
pub(super) fn swap(root: &Path, to: &str, new: &[String]) -> anyhow::Result<()> {
    let work = root.join(WORK);
    let list = List { to: to.into(), steps: plan(root, new)? };
    list.write(root)?;
    let done = list.steps.iter().try_for_each(|step| match step {
        Step::Out(name) => rename(&root.join(name), &work.join(OLD).join(name)),
        Step::In(name) => rename(&work.join(NEW).join(name), &root.join(name)),
    });
    if let Err(e) = done {
        undo(root)?;
        return Err(e);
    }
    Ok(())
}

/// Puts the old files back. Can be repeated if it was interrupted itself.
pub(super) fn undo(root: &Path) -> anyhow::Result<()> {
    let Some(list) = List::read(root)? else { return Ok(()) };
    let work = root.join(WORK);
    let mut problem = None;
    for step in list.steps.iter().rev() {
        let done = match step {
            Step::In(name) if list.placed(root, name) => rename(&root.join(name), &work.join(NEW).join(name)),
            Step::Out(name) if work.join(OLD).join(name).exists() => {
                rename(&work.join(OLD).join(name), &root.join(name))
            }
            _ => Ok(()),
        };
        // As many as possible, above all the program.
        if let Err(e) = done {
            log::error!("{e:#}");
            problem.get_or_insert(e);
        }
    }
    if let Some(e) = problem {
        bail!("The old version could not be put back. Its files are in {}\n\n{e:#}", work.join(OLD).display());
    }
    log::info!("the old version is back in place");
    forget(root)
}

/// The steps no longer matter: either all are done, or none. The list has to go before the files it is about.
fn forget(root: &Path) -> anyhow::Result<()> {
    match patiently(|| std::fs::remove_file(root.join(WORK).join(LIST))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => remove_folders(root),
    }
}

fn remove_folders(root: &Path) -> anyhow::Result<()> {
    for folder in [NEW, OLD] {
        crate::setup::delete(&root.join(WORK).join(folder))?;
    }
    Ok(())
}

/// Deletes what is left of updates, except for the download with this name. Never while steps have to be undone.
pub(super) fn clean(root: &Path, keep: Option<&str>) -> anyhow::Result<()> {
    let work = root.join(WORK);
    if !work.is_dir() || found(root)? == Found::Half {
        return Ok(());
    }
    forget(root)?;
    for e in std::fs::read_dir(&work)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let download = [".zip", ".zip.part", ".tmp", ".lock"].iter().any(|end| name.ends_with(end));
        // Another copy of the game may be downloading. Windows would not delete the file then, other systems do.
        let held = name.ends_with(".lock") && lock_file(&e.path(), true).is_err();
        if download && !held && keep.is_none_or(|k| !name.starts_with(k)) {
            _ = std::fs::remove_file(e.path());
        }
    }
    // Only works if it is empty.
    _ = std::fs::remove_dir(&work);
    Ok(())
}

/// Whether files can be added, moved and deleted where the game is.
pub(super) fn writable(root: &Path) -> bool {
    let try_out = |folder: PathBuf| {
        let (a, b) = (folder.join("game-update.test"), folder.join("game-update.test2"));
        std::fs::write(&a, "")?;
        let moved = std::fs::rename(&a, &b);
        std::fs::remove_file(if moved.is_ok() { b } else { a }).and(moved)
    };
    [root.to_path_buf(), root.join("assets")].into_iter().all(|f| try_out(f).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::tests::folder;
    use djc_song::Packer;
    use std::collections::BTreeMap;

    const OLD_TEXT: &str = if cfg!(windows) { "MZ 1" } else { "\x7fELF 1" };
    const NEW_TEXT: &str = if cfg!(windows) { "MZ 2" } else { "\x7fELF 2" };
    const OWN: [&str; 7] = [
        "songs/mine.zip",
        "exports/mine.zip",
        "userdata/scores.json",
        "userdata/replays/a.json",
        "external/tool.exe",
        "deleted/old/song.json",
        "assets/fonts/bold.ttf",
    ];

    /// On Windows, `b.png` may come back as `B.png`, which is the same file there.
    fn key(name: &str) -> String {
        if cfg!(windows) { name.to_lowercase() } else { name.into() }
    }

    /// Every file with its contents, without the folder of the update.
    fn files(root: &Path) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                let name = key(&path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                if name == WORK {
                } else if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    out.insert(name, String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    fn put(root: &Path, name: &str, text: &str) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn zip(root: &Path, files: &[(&str, &str)]) -> PathBuf {
        let path = root.join(WORK).join("9.9.9.zip");
        let mut p = Packer::create(&path).unwrap();
        for (name, text) in files {
            p.add(name, text.as_bytes(), true).unwrap();
        }
        p.add_folder("DJ Clone/songs").unwrap();
        p.finish().unwrap();
        path
    }

    /// Version 1 with files of the player, and version 2 as a zip: one picture less, another more, and a new folder.
    fn game(name: &str) -> (PathBuf, PathBuf) {
        let root = folder(name);
        for f in [PROGRAM, "Licenses.txt", "Read me.txt", "assets/sounds.bin", "assets/art/a.png", "assets/art/b.png"] {
            put(&root, f, OLD_TEXT);
        }
        OWN.iter().for_each(|f| put(&root, f, "mine"));
        let names = [
            PROGRAM,
            "Read me.txt",
            "assets/sounds.bin",
            "assets/art/B.png",
            "assets/art/c.png",
            "assets/models/x.bin",
        ]
        .map(|n| format!("{TOP}{n}"));
        let zip = zip(&root, &names.each_ref().map(|n| (n.as_str(), NEW_TEXT)));
        (root, zip)
    }

    fn is_new(root: &Path) {
        let now = files(root);
        for f in [PROGRAM, "Read me.txt", "assets/sounds.bin", "assets/art/B.png", "assets/art/c.png"] {
            assert_eq!(now.get(&key(f)).map(String::as_str), Some(NEW_TEXT), "{f}");
        }
        assert_eq!(now["assets/models/x.bin"], NEW_TEXT);
        assert!(!now.contains_key(&key("Licenses.txt")) && !now.contains_key("assets/art/a.png"), "no longer needed");
        assert!(OWN.iter().all(|f| now[*f] == "mine"));
        assert_eq!(now.len(), 6 + OWN.len());
    }

    #[test]
    fn an_update_keeps_the_players_files() {
        let (root, zip) = game("update");
        let new = unpack(&root, &zip, &mut |_| Ok(())).unwrap();
        assert_eq!(found(&root).unwrap(), Found::Nothing);
        swap(&root, "2.0.0", &new).unwrap();
        is_new(&root);
        assert_eq!(found(&root).unwrap(), Found::Done { to: "2.0.0".into() });
        // The next start.
        clean(&root, None).unwrap();
        assert!(!root.join(WORK).exists());
        is_new(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Every step fails once, because something is holding a file or it is gone.
    #[test]
    fn a_step_that_fails_undoes_the_others() {
        let (root, zip) = game("rollback");
        let before = files(&root);
        let new = unpack(&root, &zip, &mut |_| Ok(())).unwrap();
        for gone in &new {
            // As if a virus scanner took it.
            std::fs::remove_file(root.join(WORK).join(NEW).join(gone)).unwrap();
            assert!(swap(&root, "2.0.0", &new).is_err(), "{gone}");
            assert_eq!(files(&root), before, "{gone}");
            assert_eq!(found(&root).unwrap(), Found::Nothing);
            assert_eq!(unpack(&root, &zip, &mut |_| Ok(())).unwrap(), new);
        }
        swap(&root, "2.0.0", &new).unwrap();
        is_new(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The power goes out after every single step, also while it is being undone.
    #[test]
    fn an_update_that_was_cut_off_is_undone() {
        let (root, zip) = game("cut-off");
        let before = files(&root);
        let work = root.join(WORK);
        for stop in 0.. {
            let new = unpack(&root, &zip, &mut |_| Ok(())).unwrap();
            let list = List { to: "2.0.0".into(), steps: plan(&root, &new).unwrap() };
            list.write(&root).unwrap();
            for step in &list.steps[..stop] {
                match step {
                    Step::Out(n) => rename(&root.join(n), &work.join(OLD).join(n)).unwrap(),
                    Step::In(n) => rename(&work.join(NEW).join(n), &root.join(n)).unwrap(),
                }
            }
            if stop == list.steps.len() {
                assert!(matches!(found(&root).unwrap(), Found::Done { .. }));
                break;
            }
            assert_eq!(found(&root).unwrap(), Found::Half, "after {stop} steps");
            clean(&root, None).unwrap();
            assert!(work.join(LIST).exists(), "must not be cleaned up");
            // Undoing it is interrupted too.
            if let Some(Step::In(n)) = list.steps[..stop].last() {
                rename(&root.join(n), &work.join(NEW).join(n)).unwrap();
            }
            undo(&root).unwrap();
            assert_eq!(files(&root), before, "after {stop} steps");
        }
        is_new(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn files_that_are_held_or_in_the_way() {
        let (root, zip) = game("held");
        // A folder where a file has to go.
        put(&root, "assets/models/x.bin/own.txt", "mine");
        let before = files(&root);
        let new = unpack(&root, &zip, &mut |_| Ok(())).unwrap();
        assert!(swap(&root, "2.0.0", &new).unwrap_err().to_string().contains("in the way"));
        assert_eq!(files(&root), before);
        std::fs::remove_dir_all(root.join("assets/models")).unwrap();
        // Something else has the file open for a moment. Windows then does not allow to move it.
        let mut open = std::fs::OpenOptions::new();
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut open, 1);
        let held = open.read(true).open(root.join("assets/art/b.png")).unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            drop(held);
        });
        swap(&root, "2.0.0", &new).unwrap();
        scanner.join().unwrap();
        is_new(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn strange_zips_are_refused() {
        let root = folder("strange");
        let program = format!("{TOP}{PROGRAM}");
        let good = [(program.as_str(), NEW_TEXT), ("DJ Clone/assets/sounds.bin", "x")];
        let all = |name| [&good[..], &[(name, "x")]].concat();
        assert_eq!(unpack(&root, &zip(&root, &good), &mut |_| Ok(())).unwrap().len(), 2);
        for name in [
            "DJ Clone/../../evil.exe",
            "DJ Clone/..\\evil.exe",
            "DJ Clone/C:/evil.exe",
            "DJ Clone//evil.exe",
            "/DJ Clone/evil.exe",
            "Other/evil.exe",
            "evil.exe",
            "DJ Clone/songs/evil.zip",
            "DJ Clone/UserData/settings.json",
            "DJ Clone/userdata./settings.json",
            "DJ Clone/userdata /settings.json",
            "DJ Clone/USERDA~1/settings.json",
            "DJ Clone/exports/x",
            "DJ Clone/external/x",
            "DJ Clone/deleted/x",
            "DJ Clone/game-update/steps.json",
            "DJ Clone/userdata",
            "DJ Clone/Read me.txt:stream",
            "DJ Clone/assets/nul.txt",
            "DJ Clone/COM1",
            "DJ Clone/assets/é.png",
        ] {
            let e = unpack(&root, &zip(&root, &all(name)), &mut |_| Ok(())).unwrap_err().to_string();
            assert!(e.contains("unexpected file"), "{name}: {e}");
        }
        let error = |files: &[(&str, &str)]| {
            unpack(&root, &zip(&root, files), &mut |_| Ok(())).map(|_| ()).unwrap_err().to_string()
        };
        assert!(error(&good[..1]).contains("sounds.bin is missing"));
        assert!(error(&good[1..]).contains(&format!("{PROGRAM} is missing")));
        assert!(error(&[(&program, "<html>"), good[1]]).contains("not a program"));
        let e = unpack(&root, &zip(&root, &good), &mut |_| bail!("Stopped")).unwrap_err();
        assert_eq!(e.to_string(), "Stopped");
        std::fs::write(root.join(WORK).join("9.9.9.zip"), "nothing").unwrap();
        assert!(unpack(&root, &root.join(WORK).join("9.9.9.zip"), &mut |_| Ok(())).is_err());
        assert_eq!(files(&root).len(), 0, "nothing got out of the folder of the update");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_known_files_are_cleaned_up() {
        let root = folder("clean");
        for f in ["1.2.0.zip.part", "1.3.0.zip.part", "new/x", "old/x", "mine.txt"] {
            put(&root, &format!("{WORK}/{f}"), "x");
        }
        clean(&root, Some("1.3.0")).unwrap();
        let mut left: Vec<_> = std::fs::read_dir(root.join(WORK)).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["1.3.0.zip.part", "mine.txt"]);
        put(&root, "assets/sounds.bin", "x");
        assert!(writable(&root) && !writable(&root.join("none")));
        std::fs::remove_dir_all(root).unwrap();
    }
}
