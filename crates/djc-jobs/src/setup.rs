//! Downloads and installs the tools. Pausing, closing the game or losing the connection keeps what is already there.

use crate::fetch::{File, News, fetch};
use crate::kit::{Kit, Part, Parts, parts};
use crate::run::run;
use crate::{Progress, Tools, stems, timing};
use anyhow::{Context, bail, ensure};
use djc_platform::{Tool, Web, calm_thread, free_space};
use serde::{Deserialize, Serialize};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Only a folder with this file is ours to clean up.
const OURS: &str = "made by DJ Clone.txt";
const OURS_TEXT: &str = "DJ Clone downloaded the programs in this folder. Its editor uses them to find beats and to split \
                         songs.\r\nRemove them in the game: Settings, Editor tools.\r\n";
const STATE: &str = "download.json";
const DOWNLOADS: &str = "downloads";
const UNFINISHED: &str = "unfinished";

/// Kept on the disk, to carry on after the game was closed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    kit: Kit,
    /// Not paused.
    going: bool,
}

impl State {
    fn read(external: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(external.join(STATE)).ok()?).ok()
    }
    fn write(self, external: &Path) -> anyhow::Result<()> {
        Ok(std::fs::write(external.join(STATE), serde_json::to_vec(&self)?)?)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Getting,
    /// No connection. Tries again by itself.
    Offline,
    /// What it is doing, and how much of that is done.
    Installing(&'static str, f32),
    Stopping,
    Failed(String),
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub phase: Phase,
    /// Bytes.
    pub done: u64,
    pub total: u64,
    /// Bytes per second.
    pub speed: f32,
}

/// Asks for the last byte of every file, and lists those that are gone, have changed, or cannot be continued after a
/// pause.
pub fn check_sources() -> anyhow::Result<Vec<String>> {
    let web = Web::new()?;
    let mut problems = vec![];
    for f in parts().values().flat_map(|p| &p.files) {
        let answer = web.get(&f.url, f.size - 1).and_then(|mut r| {
            let mut rest = vec![];
            if r.status == 206 {
                std::io::Read::read_to_end(&mut r, &mut rest)?;
            }
            Ok((r.status, r.from, rest.len()))
        });
        match answer {
            Ok((206, from, 1)) if from == f.size - 1 => {}
            other => problems.push(format!("{}: {other:?}", f.name)),
        }
    }
    Ok(problems)
}

/// What is still to do, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Need {
    pub total: u64,
    /// Already downloaded.
    pub have: u64,
    /// Free space this takes for a while.
    pub space: u64,
}

#[derive(Default)]
struct Shared {
    status: Mutex<Status>,
    stop: AtomicBool,
}

impl Shared {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn phase(&self, phase: Phase) {
        let mut s = self.status();
        // The thread may take a moment to notice.
        if s.phase != Phase::Stopping {
            s.phase = phase;
        }
    }
    fn go_on(&self) -> anyhow::Result<()> {
        ensure!(!self.stop.load(Relaxed), "Stopped");
        Ok(())
    }
}

#[derive(Default)]
struct Running {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

pub struct Setup {
    running: Mutex<Option<Running>>,
    /// Goes up when a tool was installed or removed.
    changes: AtomicU32,
}

/// The one for the whole game. It works in the background, whatever screen is open.
pub fn setup() -> &'static Setup {
    static SETUP: Setup = Setup { running: Mutex::new(None), changes: AtomicU32::new(0) };
    &SETUP
}

impl Setup {
    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn status(&self) -> Status {
        self.running().as_ref().map(|r| r.shared.status().clone()).unwrap_or_default()
    }

    pub fn busy(&self) -> bool {
        self.running().as_ref().is_some_and(|r| r.thread.as_ref().is_some_and(|t| !t.is_finished()))
    }

    pub fn changes(&self) -> u32 {
        self.changes.load(Relaxed)
    }

    /// Continues a download that was going when the game was closed.
    pub fn carry_on(&'static self, tools: &Tools) {
        if let Some(State { kit, going: true }) = State::read(&tools.external) {
            log::info!("continuing the download of the tools");
            self.start(tools, kit);
        }
    }

    /// The set that was chosen, or the best one for this computer.
    pub fn kit(&self, tools: &Tools) -> Kit {
        State::read(&tools.external).map_or_else(Kit::best, |s| s.kit)
    }

    pub fn start(&'static self, tools: &Tools, kit: Kit) {
        let external = tools.external.clone();
        self.work(move |shared| {
            std::fs::create_dir_all(&external)?;
            let _only = lock(&external)?;
            State { kit, going: true }.write(&external)?;
            let result = install(&external, kit, parts(), shared, &self.changes);
            // Not reached if the game is closed, so the next start carries on.
            State { kit, going: false }.write(&external)?;
            result
        });
    }

    /// Keeps what was downloaded.
    pub fn pause(&self) {
        if let Some(r) = &*self.running() {
            r.shared.stop.store(true, Relaxed);
            let mut s = r.shared.status();
            if !matches!(s.phase, Phase::Idle | Phase::Failed(_)) {
                s.phase = Phase::Stopping;
            }
        }
    }

    /// Deletes everything that was downloaded.
    pub fn remove(&'static self, tools: &Tools) {
        let external = tools.external.clone();
        self.work(move |shared| {
            shared.phase(Phase::Installing("Removing the tools", 0.0));
            let done = remove(&external);
            self.changes.fetch_add(1, Relaxed);
            done
        });
    }

    /// Whether `remove` can do anything.
    pub fn removable(&self, tools: &Tools) -> bool {
        tools.external.join(OURS).is_file()
    }

    fn work(&'static self, work: impl FnOnce(&Shared) -> anyhow::Result<()> + Send + 'static) {
        let mut running = self.running();
        if running
            .as_ref()
            .is_some_and(|r| !r.shared.stop.load(Relaxed) && r.thread.as_ref().is_some_and(|t| !t.is_finished()))
        {
            return;
        }
        let before = running.take().and_then(|r| r.thread);
        let shared = Arc::new(Shared::default());
        shared.phase(Phase::Getting);
        let s = shared.clone();
        let thread = std::thread::spawn(move || {
            // One that was paused a moment ago.
            if let Some(t) = before {
                _ = t.join();
            }
            calm_thread();
            let result = work(&s);
            let mut status = s.status();
            status.phase = match result {
                Err(e) if !s.stop.load(Relaxed) => {
                    log::warn!("{e:#}");
                    Phase::Failed(format!("{e:#}"))
                }
                _ => Phase::Idle,
            };
        });
        *running = Some(Running { shared, thread: Some(thread) });
    }
}

/// Two running games must not write to the same files.
fn lock(external: &Path) -> anyhow::Result<std::fs::File> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create(true).truncate(false).share_mode(0);
    how.open(external.join("download.lock")).context("The tools are already being downloaded by another window")
}

/// Parts that are installed together, and how.
struct Group {
    parts: Vec<&'static str>,
    install: fn(&Path, &[&Part], &Shared) -> anyhow::Result<()>,
}

/// Beats go first, because fitting songs together needs them.
fn groups(external: &Path, kit: Kit) -> Vec<Group> {
    let mut all = vec![];
    if timing::python(external).is_none() {
        all.push(Group { parts: vec!["beats", kit.torch()], install: install_beats });
    }
    if stems::models(external).is_none() {
        all.push(Group { parts: vec!["demucs"], install: install_files });
    }
    if stems::program(external).is_none() {
        all.push(Group { parts: vec![kit.uvr()], install: install_uvr });
    }
    all
}

pub fn need(tools: &Tools, kit: Kit) -> Need {
    need_of(&tools.external, kit, parts())
}

fn need_of(external: &Path, kit: Kit, parts: &Parts) -> Need {
    let groups = groups(external, kit);
    let sizes = |g: &Group| g.parts.iter().map(|p| parts[*p].size()).sum::<u64>();
    let files = groups.iter().flat_map(|g| &g.parts).flat_map(|p| &parts[*p].files);
    let have = files.map(|f| had(external, f)).sum();
    let unpacked: u64 = groups.iter().flat_map(|g| &g.parts).map(|p| parts[*p].unpacked).sum();
    // Downloads are deleted after each group.
    let most = groups.iter().map(sizes).max().unwrap_or(0);
    Need { total: groups.iter().map(sizes).sum(), have, space: (unpacked + most).saturating_sub(have) }
}

fn had(external: &Path, f: &File) -> u64 {
    let size = |name: &str| external.join(DOWNLOADS).join(name).metadata().map(|m| m.len()).ok();
    size(&f.name).or_else(|| size(&format!("{}.part", f.name))).unwrap_or(0).min(f.size)
}

fn install(external: &Path, kit: Kit, parts: &Parts, shared: &Shared, changes: &AtomicU32) -> anyhow::Result<()> {
    // A folder that somebody filled by hand is used, but never cleaned up.
    let own = |e: std::io::Result<std::fs::DirEntry>| {
        e.is_ok_and(|e| [STATE, "download.lock"].iter().any(|n| e.file_name() == *n))
    };
    if !external.join(OURS).exists() && std::fs::read_dir(external)?.all(own) {
        std::fs::write(external.join(OURS), OURS_TEXT)?;
    }
    let need = need_of(external, kit, parts);
    let free = free_space(external).unwrap_or(u64::MAX);
    ensure!(
        free >= need.space,
        "There is too little space: this needs {} GB for a while, and {} GB are free",
        need.space.div_ceil(1_000_000_000),
        free / 1_000_000_000
    );
    let downloads = external.join(DOWNLOADS);
    std::fs::create_dir_all(&downloads)?;
    let web = Web::new()?;
    let mut speed = Speed::default();
    *shared.status() = Status { phase: Phase::Getting, done: need.have, total: need.total, speed: 0.0 };
    let groups = groups(external, kit);
    // Bytes of complete files, and what is already there of the ones that follow.
    let (mut before, mut later) = (0, need.have);
    for g in &groups {
        let wanted: Vec<&Part> = g.parts.iter().map(|p| &parts[*p]).collect();
        for f in wanted.iter().flat_map(|p| &p.files) {
            later -= had(external, f);
            fetch(&web, f, &downloads, &mut |news| {
                match news {
                    News::Have(b) => {
                        let mut s = shared.status();
                        s.done = before + b + later;
                        s.speed = speed.at(s.done);
                        drop(s);
                        shared.phase(Phase::Getting);
                    }
                    News::Offline => shared.phase(Phase::Offline),
                    News::Checking => {}
                }
                shared.go_on().is_ok()
            })?;
            before += f.size;
        }
        shared.go_on()?;
        (g.install)(external, &wanted, shared)?;
        changes.fetch_add(1, Relaxed);
        for f in wanted.iter().flat_map(|p| &p.files) {
            _ = std::fs::remove_file(downloads.join(&f.name));
        }
    }
    _ = std::fs::remove_dir(&downloads);
    Ok(())
}

/// Bytes per second, over the last few seconds.
#[derive(Default)]
struct Speed(std::collections::VecDeque<(Instant, u64)>);

impl Speed {
    fn at(&mut self, bytes: u64) -> f32 {
        let now = Instant::now();
        if self.0.back().is_none_or(|b| now - b.0 > Duration::from_millis(200)) {
            self.0.push_back((now, bytes));
        }
        while self.0.len() > 25 {
            self.0.pop_front();
        }
        match self.0.front() {
            Some(&(t, from)) if now - t > Duration::from_millis(200) => {
                bytes.saturating_sub(from) as f32 / (now - t).as_secs_f32()
            }
            _ => 0.0,
        }
    }
}

/// Runs a program to its end. Pausing kills it.
fn finish(command: &mut Command, shared: &Shared) -> anyhow::Result<()> {
    let progress = Progress::default();
    run(command, &progress, |_| {
        if shared.stop.load(Relaxed) {
            progress.stop();
        }
    })
}

fn install_files(external: &Path, parts: &[&Part], shared: &Shared) -> anyhow::Result<()> {
    for f in parts.iter().flat_map(|p| &p.files) {
        unpack(external, f, external, shared)?;
    }
    Ok(())
}

fn install_uvr(external: &Path, parts: &[&Part], shared: &Shared) -> anyhow::Result<()> {
    shared.phase(Phase::Installing("Installing the stem tool. This takes a few minutes", 0.0));
    let folder = external.join("uvr");
    let marker = external.join(stems::UNFINISHED);
    ensure!(!folder.exists() || marker.exists(), "{} already exists. Move it away first", folder.display());
    std::fs::write(&marker, "")?;
    // It finds its other files next to it.
    let setup = external.join(DOWNLOADS).join(&parts[0].files[0].name);
    let mut c = Command::new(setup);
    c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/NOICONS", "/TASKS="]);
    c.arg(format!("/DIR={}", folder.display()));
    finish(&mut c, shared).context("The stem tool could not be installed")?;
    std::fs::remove_file(&marker)?;
    ensure!(stems::program(external).is_some(), "The stem tool could not be installed");
    Ok(())
}

fn install_beats(external: &Path, parts: &[&Part], shared: &Shared) -> anyhow::Result<()> {
    // `mapper-env` goes last, because the tool counts as installed once it is there.
    let targets = ["cache/huggingface", "mapperatorinator", "models/mapperatorinator-v32", "mapper-env"];
    if !external.join(OURS).exists() {
        for t in targets.map(|t| external.join(t)) {
            ensure!(!t.exists(), "{} already exists. Move it away first", t.display());
        }
    }
    let stage = external.join(UNFINISHED);
    delete(&stage)?;
    let total: u64 = parts.iter().map(|p| p.size()).sum();
    let mut done = 0;
    for f in parts.iter().flat_map(|p| &p.files) {
        shared.phase(Phase::Installing("Unpacking the beat tool", done as f32 / total as f32));
        shared.go_on()?;
        unpack(external, f, &stage, shared)?;
        done += f.size;
    }
    spread_wheels(&stage.join("mapper-env"))?;

    shared.phase(Phase::Installing("Testing the beat tool. This takes a few minutes", 0.0));
    name_revisions(&stage.join("cache/huggingface/hub"))?;
    timing::try_out(&stage, |c| finish(c, shared)).context("The beat tool does not run on this computer")?;
    for t in targets {
        let to = external.join(t);
        delete(&to)?;
        std::fs::create_dir_all(to.parent().context("no folder")?)?;
        patiently(|| std::fs::rename(stage.join(t), &to)).with_context(|| to.display().to_string())?;
    }
    delete(&stage)
}

/// Puts a downloaded file where it belongs in `root`.
fn unpack(external: &Path, f: &File, root: &Path, shared: &Shared) -> anyhow::Result<()> {
    let from = external.join(DOWNLOADS).join(&f.name);
    let to = root.join(f.to.as_deref().context("no folder")?);
    std::fs::create_dir_all(&to)?;
    if ![".whl", ".zip", ".tar.gz"].iter().any(|e| f.name.ends_with(e)) {
        let to = to.join(f.rename.as_ref().unwrap_or(&f.name));
        _ = std::fs::remove_file(&to);
        // A second name for the same file takes no space. Not every drive can do that.
        if std::fs::hard_link(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
        }
        return Ok(());
    }
    // Part of Windows since 2018. Reads zip files too.
    let windows = PathBuf::from(std::env::var_os("SystemRoot").context("Windows was not found")?);
    let mut c = Command::new(windows.join("System32").join("tar.exe"));
    c.arg("-xf").arg(from).arg("-C").arg(to).arg(format!("--strip-components={}", f.strip)).args(&f.inner);
    finish(&mut c, shared).with_context(|| format!("{} could not be unpacked", f.name))
}

/// Hugging Face's cache looks up which snapshot is the current one.
fn name_revisions(hub: &Path) -> anyhow::Result<()> {
    for model in std::fs::read_dir(hub)? {
        let model = model?.path();
        for snapshot in std::fs::read_dir(model.join("snapshots"))? {
            std::fs::create_dir_all(model.join("refs"))?;
            std::fs::write(model.join("refs/main"), snapshot?.file_name().to_string_lossy().as_bytes())?;
        }
    }
    Ok(())
}

/// Python packages can have a `.data` folder, with files for other places.
fn spread_wheels(python: &Path) -> anyhow::Result<()> {
    let site = python.join("Lib/site-packages");
    for e in std::fs::read_dir(&site)? {
        let path = e?.path();
        if path.extension().is_none_or(|e| e != "data") || !path.is_dir() {
            continue;
        }
        for (part, to) in [("purelib", &*site), ("platlib", &site), ("data", python)] {
            if path.join(part).is_dir() {
                merge(&path.join(part), to)?;
            }
        }
        delete(&path)?;
    }
    Ok(())
}

fn merge(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let to = to.join(e.file_name());
        if e.path().is_dir() && to.is_dir() {
            merge(&e.path(), &to)?;
        } else {
            patiently(|| std::fs::rename(e.path(), &to))?;
        }
    }
    Ok(())
}

/// The error of Windows for a file that another program has open.
const IN_USE: i32 = 32;

/// Virus scanners hold on to new files for a moment.
pub(crate) fn patiently<T>(what: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..20 {
        match what() {
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(IN_USE) => {
                std::thread::sleep(Duration::from_millis(500))
            }
            done => return done,
        }
    }
    what()
}

pub(crate) fn delete(folder: &Path) -> anyhow::Result<()> {
    if folder.exists() {
        patiently(|| std::fs::remove_dir_all(folder)).with_context(|| folder.display().to_string())?;
    }
    Ok(())
}

fn remove(external: &Path) -> anyhow::Result<()> {
    if !external.join(OURS).is_file() {
        bail!("{} was not made by the game", external.display());
    }
    let _only = lock(external)?;
    let uninstall = external.join("uvr/unins000.exe");
    if uninstall.is_file() {
        // Also takes it out of Windows' list of apps. It works in a second process, which deletes this file at the end.
        let mut tool = Tool::start(Command::new(&uninstall).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]))?;
        let start = Instant::now();
        while uninstall.exists() && start.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(200));
        }
        _ = tool.child.try_wait();
    }
    for part in ["uvr", "mapper-env", "mapperatorinator", "models", "cache", DOWNLOADS, UNFINISHED] {
        delete(&external.join(part))?;
    }
    for file in [stems::UNFINISHED, STATE, OURS] {
        _ = std::fs::remove_file(external.join(file));
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::fetch::tests::{Mood, describe, folder, serve};
    use std::collections::HashMap;

    /// Tools that are complete except for the stem model, and a list with that model on a test server.
    fn half_there(name: &str, moods: Vec<Mood>) -> (PathBuf, Parts) {
        let dir = folder(name);
        for f in ["mapper-env/python.exe", "uvr/UVR_CLI.exe"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let bodies = [("htdemucs.yaml".to_string(), vec![1; 100]), ("model.th".into(), vec![2; 900_000])];
        let (address, _) = serve(bodies.to_vec(), moods);
        let to = Some("models/uvr/Demucs_Models/v3_v4_repo".to_string());
        let files = bodies.iter().map(|(n, b)| File { to: to.clone(), ..describe(&address, n, b) }).collect();
        (dir, HashMap::from([("demucs".into(), Part { unpacked: 1_000_000, files })]))
    }

    #[test]
    fn only_what_is_missing_is_downloaded() {
        let (dir, parts) = half_there("missing", vec![]);
        let need = need_of(&dir, Kit::Gtx, &parts);
        assert_eq!((need.total, need.have, need.space), (900_100, 0, 1_900_100));
        let (shared, changes) = (Shared::default(), AtomicU32::new(0));
        install(&dir, Kit::Gtx, &parts, &shared, &changes).unwrap();
        assert!(stems::models(&dir).is_some() && !dir.join(DOWNLOADS).exists());
        assert_eq!(changes.load(Relaxed), 1);
        assert_eq!(need_of(&dir, Kit::Gtx, &parts), Need::default());
        // It was filled by hand before, so the game must not clean it up.
        assert!(!dir.join(OURS).exists() && remove(&dir).is_err());
        assert!(dir.join("uvr/UVR_CLI.exe").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pause_keeps_what_is_there() {
        let (dir, parts) = half_there("pause", vec![Mood::Fine, Mood::Drops(400_000)]);
        let (shared, changes) = (Arc::new(Shared::default()), AtomicU32::new(0));
        let stop = shared.clone();
        // The connection drops in the second file, and the player pauses.
        let waiting = std::thread::spawn(move || {
            while stop.status().phase != Phase::Offline {
                std::thread::sleep(Duration::from_millis(5));
            }
            stop.stop.store(true, Relaxed);
        });
        assert!(install(&dir, Kit::Gtx, &parts, &shared, &changes).is_err());
        waiting.join().unwrap();
        assert_eq!(need_of(&dir, Kit::Gtx, &parts).have, 400_100);
        let shared = Shared::default();
        install(&dir, Kit::Gtx, &parts, &shared, &changes).unwrap();
        assert_eq!(shared.status().done, 900_100);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_choice_and_the_download_outlive_the_game() {
        let dir = folder("state");
        assert!(State::read(&dir).is_none());
        let state = State { kit: Kit::Radeon, going: true };
        state.write(&dir).unwrap();
        assert_eq!(State::read(&dir), Some(state));
        let one = lock(&dir).unwrap();
        assert!(lock(&dir).is_err());
        drop(one);
        assert!(lock(&dir).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn data_folders_of_packages_are_spread() {
        let dir = folder("wheels");
        let site = dir.join("Lib/site-packages");
        for f in ["a/one.py", "a-1.data/purelib/a/two.py", "a-1.data/data/share/x", "a-1.data/scripts/a.exe"] {
            std::fs::create_dir_all(site.join(f).parent().unwrap()).unwrap();
            std::fs::write(site.join(f), "").unwrap();
        }
        spread_wheels(&dir).unwrap();
        assert!(site.join("a/one.py").exists() && site.join("a/two.py").exists() && dir.join("share/x").exists());
        assert!(!site.join("a-1.data").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
