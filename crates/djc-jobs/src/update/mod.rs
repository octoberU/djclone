//! Finds a newer version of the game on GitHub, and installs it when the player asks for it.

mod install;
mod release;

pub use install::{PROGRAM, owns};
pub use release::{PAGE, Release, version};

use crate::fetch::{News, fetch};
use crate::{Job, Progress};
use anyhow::{Context, ensure};
use djc_platform::{Sha256, Web};
use install::{Found, WORK};
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Open for as long as the game runs, so that no copy of it is updated while another one uses the same files.
static RUNNING: Mutex<Option<File>> = Mutex::new(None);
/// Seconds to wait for another copy that is installing or closing.
const PATIENCE: u64 = 30;

fn lock(root: &Path, alone: bool) -> std::io::Result<File> {
    const SHARE_READ_WRITE: u32 = 3;
    let mut how = OpenOptions::new();
    how.read(true).write(true).create(true).truncate(false).share_mode(if alone { 0 } else { SHARE_READ_WRITE });
    how.open(root.join("userdata/running.lock"))
}

fn hold(file: Option<File>) {
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = file;
}

/// Goes before everything else in the game. Waits for a copy that is just being replaced by this one, and undoes an
/// update that was cut off. Returns false if this copy is an old one that was started during an update.
pub fn enter(root: &Path, running: &str) -> anyhow::Result<bool> {
    std::fs::create_dir_all(root.join("userdata"))?;
    let until = Instant::now() + Duration::from_secs(PATIENCE);
    let mut waited = false;
    loop {
        // Checked again every time, as the other copy may be about to finish.
        let half = match install::found(root) {
            Ok(found) => found == Found::Half,
            Err(e) => {
                log::error!("{e:#}");
                false
            }
        };
        match lock(root, half) {
            // It may have changed just before the lock.
            Ok(_) if half != matches!(install::found(root), Ok(Found::Half)) => {}
            Ok(_) if half => {
                log::warn!("an update was cut off");
                install::undo(root)?;
            }
            Ok(file) => {
                hold(Some(file));
                let new = install::found(root).ok();
                let other =
                    matches!(new, Some(Found::Done { to }) if release::version(&to) != release::version(running));
                return Ok(!(waited && other));
            }
            Err(e) if Instant::now() > until => {
                ensure!(!half, "An update was cut off. Close all windows of DJ Clone, then start it again.");
                log::warn!("running.lock: {e}");
                return Ok(true);
            }
            Err(_) => {
                waited = true;
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Whether there is a newer version. Cloning it shares the answer.
#[derive(Clone, Default)]
pub struct Updates {
    found: Arc<OnceLock<Release>>,
    asked: Arc<OnceLock<()>>,
}

impl Updates {
    /// Asks GitHub in the background, once. Without an answer there is no update, which is not worth a message.
    pub fn look(&self, root: &Path, running: &str) {
        let Some(running) = release::version(running) else { return };
        if self.asked.set(()).is_err() {
            return;
        }
        let (root, found) = (root.to_path_buf(), self.found.clone());
        std::thread::spawn(move || match Web::new().map_err(Into::into).and_then(|w| release::latest(&w)) {
            Ok(Some(new)) if new.version > running => {
                log::info!("version {} is available", new.name());
                _ = found.set(new);
            }
            Ok(_) => {
                log::info!("this is the newest version");
                tidy(&root);
            }
            Err(e) => log::info!("no answer about new versions: {e:#}"),
        });
    }

    pub fn found(&self) -> Option<&Release> {
        self.found.get()
    }
}

/// Deletes the old version, once the new one has started well. Keeps a download that was cancelled.
pub fn clean_up(root: &Path) {
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        if matches!(install::found(&root), Ok(Found::Done { .. })) {
            tidy(&root);
        }
    });
}

fn tidy(root: &Path) {
    if let Err(e) = install::clean(root, None) {
        log::warn!("the old version could not be deleted: {e:#}");
    }
}

/// Whether the game can replace itself: it is where the zip put it, and may write there.
pub fn possible(root: &Path, release: &Release) -> bool {
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    release.package.is_some()
        && std::env::current_exe().is_ok_and(|exe| same(&exe, &root.join(PROGRAM)))
        && install::writable(root)
}

/// A version that is unpacked and ready to go in.
pub struct Ready {
    root: PathBuf,
    version: String,
    files: Vec<String>,
}

pub const OFFLINE: &str = "No connection";
/// The part of the progress that is the download.
const DOWNLOAD: f32 = 0.95;

/// Downloads and checks a version. Nothing in the game changes yet. Dropping the job cancels it, and what was
/// downloaded is used the next time.
pub fn download(root: &Path, release: &Release) -> Job<Ready> {
    let (root, release) = (root.to_path_buf(), release.clone());
    Job::start(move |p| prepare(root, &release, p))
}

fn prepare(root: PathBuf, release: &Release, p: &Progress) -> anyhow::Result<Ready> {
    let file = release.package.as_ref().context("There is nothing to download")?;
    let work = root.join(WORK);
    std::fs::create_dir_all(&work)?;
    let _only = loop {
        // One that was cancelled a moment ago, or another copy of the game.
        match OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(work.join("download.lock"))
        {
            Ok(lock) => break lock,
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
        p.check()?;
    };
    install::clean(&root, Some(&release.name()))?;
    let zip = fetch(&Web::new()?, file, &work, &mut |news| {
        p.stage(if matches!(news, News::Offline) { OFFLINE } else { "" });
        if let News::Have(bytes) = news {
            p.part(bytes as f32 / file.size as f32 * DOWNLOAD);
        }
        !p.stopped()
    })?;
    // `fetch` trusts a file that was complete earlier. This is also the place to check a signature, if there is one
    // some day.
    if sum(&zip)? != file.sha256 {
        std::fs::remove_file(&zip)?;
        anyhow::bail!("The download is damaged");
    }
    let files = install::unpack(&root, &zip, &mut |part| {
        p.part(DOWNLOAD + (1.0 - DOWNLOAD) * part);
        p.check()
    })?;
    p.check()?;
    p.part(1.0);
    Ok(Ready { version: release.name(), root, files })
}

fn sum(file: &Path) -> anyhow::Result<String> {
    let mut hash = Sha256::new()?;
    hash.add(&std::fs::read(file)?)?;
    Ok(hash.finish()?)
}

/// Replaces the game and starts the new version, which waits until this one has closed. After an error the old version
/// is in place again. The game must stay open until this is done.
pub fn install(ready: Ready, args: Vec<String>) -> Job<()> {
    Job::start(move |_| {
        let Ready { root, version, files } = ready;
        // Not at the same time as the lock for one copy.
        hold(None);
        let alone = crate::setup::patiently(|| lock(&root, true));
        let result = match alone {
            Ok(file) => {
                hold(Some(file));
                replace(&root, &version, &files, |program| {
                    Command::new(program).args(args).current_dir(&root).spawn().map(|_| ())
                })
            }
            Err(_) => Err(anyhow::anyhow!("DJ Clone is open twice. Close the other window")),
        };
        if result.is_err() {
            hold(None);
            hold(lock(&root, false).ok());
        }
        result
    })
}

fn replace(
    root: &Path,
    version: &str,
    files: &[String],
    start: impl FnOnce(&Path) -> std::io::Result<()>,
) -> anyhow::Result<()> {
    install::swap(root, version, files)?;
    if let Err(e) = start(&root.join(PROGRAM)) {
        install::undo(root)?;
        return Err(e).context("The new version could not be started");
    }
    log::info!("version {version} is installed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::tests::{Mood, describe, folder, serve};
    use djc_song::Packer;

    fn zip(dir: &Path) -> Vec<u8> {
        let path = dir.join("made.zip");
        let mut p = Packer::create(&path).unwrap();
        for name in [PROGRAM, "assets/sounds.bin"] {
            p.add(&format!("DJ Clone/{name}"), b"MZ new", false).unwrap();
        }
        p.finish().unwrap();
        std::fs::read(path).unwrap()
    }

    fn game(name: &str, moods: Vec<Mood>) -> (PathBuf, Release) {
        let root = folder(name);
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        for f in [PROGRAM, "assets/sounds.bin", "userdata/scores.json"] {
            std::fs::write(root.join(f), "old").unwrap();
        }
        let body = zip(&root);
        let (address, _) = serve(vec![("2.0.0.zip".into(), body.clone())], moods);
        let package = Some(describe(&address, "2.0.0.zip", &body));
        (root, Release { version: [2, 0, 0], notes: String::new(), package })
    }

    #[test]
    fn a_release_is_downloaded_and_installed() {
        let (root, release) = game("whole-update", vec![Mood::Drops(100), Mood::Fine]);
        let ready = download(&root, &release).wait().unwrap();
        let text = |f: &str| std::fs::read_to_string(root.join(f)).unwrap();
        assert_eq!(text(PROGRAM), "old");
        // The new program does not start, so the old one comes back.
        let e = replace(&root, &ready.version, &ready.files, |_| Err(std::io::Error::other("blocked"))).unwrap_err();
        assert!(format!("{e:#}").contains("blocked"));
        assert_eq!((text(PROGRAM), text("assets/sounds.bin")), ("old".into(), "old".into()));
        // Another try takes the same download.
        let ready = download(&root, &release).wait().unwrap();
        replace(&root, &ready.version, &ready.files, |p| {
            assert_eq!(std::fs::read(p).unwrap(), b"MZ new");
            Ok(())
        })
        .unwrap();
        assert_eq!((text(PROGRAM), text("userdata/scores.json")), ("MZ new".into(), "old".into()));
        assert!(!possible(&root, &release), "this test is not the program in that folder");
        tidy(&root);
        assert!(!root.join(WORK).exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cancelled_download_goes_on_later() {
        let (root, release) = game("cancelled-update", vec![Mood::Drops(100), Mood::Missing]);
        let job = download(&root, &release);
        let until = Instant::now() + Duration::from_secs(10);
        while job.stage() != OFFLINE && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(job);
        // Waits until the first one has let go of the file. The server has nothing for it.
        assert!(download(&root, &release).wait().is_err());
        assert_eq!(std::fs::read(root.join(PROGRAM)).unwrap(), b"old");
        assert!(download(&root, &release).wait().is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_download_that_was_damaged_later_is_noticed() {
        let (root, release) = game("damaged-update", vec![]);
        download(&root, &release).wait().unwrap();
        let zip = root.join(WORK).join("2.0.0.zip");
        let mut bytes = std::fs::read(&zip).unwrap();
        bytes[60] ^= 1;
        std::fs::write(&zip, bytes).unwrap();
        assert!(download(&root, &release).wait().is_err());
        assert!(download(&root, &release).wait().is_ok());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_of_the_game_wait_for_each_other() {
        let root = folder("copies");
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let one = lock(&root, false).unwrap();
        let two = lock(&root, false).unwrap();
        assert!(lock(&root, true).is_err(), "no update while two are open");
        drop((one, two));
        let alone = lock(&root, true).unwrap();
        let there = root.clone();
        let next = std::thread::spawn(move || {
            let began = Instant::now();
            (enter(&there, "1.0.0").unwrap(), began.elapsed())
        });
        std::thread::sleep(Duration::from_millis(400));
        drop(alone);
        let (goes_on, time) = next.join().unwrap();
        assert!(goes_on && time >= Duration::from_millis(300), "{time:?}");
        hold(None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
