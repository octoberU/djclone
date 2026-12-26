//! Builds the release: a zip file for players, and the same files in a folder to try it.
//!
//! The compiler embeds source paths in the executable. They are remapped here, and every file is checked for the name
//! of the user, the computer and local folders before it is packed.

use crate::licenses;
use crate::private::Private;
use anyhow::{Context, Result, ensure};
use djc_audio::Pack;
use djc_jobs::update::owns;
use djc_song::Packer;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const NAME: &str = "DJ Clone";
const READ_ME: &str = include_str!("../player/Read me.txt");
/// Folders that a new build replaces. Older builds had the sounds in two of them.
const REPLACED: [&str; 3] = ["art", "music", "sfx"];

/// A file of the release: its path in the game's folder, and its contents.
pub type File = (String, Vec<u8>);

pub fn make() -> Result<()> {
    let root = std::env::current_dir()?;
    ensure!(root.join("assets/art").is_dir(), "run this in the project folder");
    let build = stamp(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs());
    let version = format!("{} build {build}", env!("CARGO_PKG_VERSION"));
    let files = files(&root, &compile(&root, &version, None)?, &version)?;
    for (name, _) in &files {
        ensure!(
            owns(name),
            "{name} is not in the list of `djc-jobs/src/update/install.rs`, so no update would remove it"
        );
    }
    let private = Private::here(&root);
    for (name, bytes) in &files {
        private.check(name, bytes)?;
    }

    let dist = root.join("dist");
    std::fs::create_dir_all(&dist)?;
    let zip = dist.join(format!("DJ-Clone-{}-{build}.zip", env!("CARGO_PKG_VERSION")));
    pack(&zip, &files)?;
    if let Err(e) = private.check(&zip.display().to_string(), &read(&zip)?) {
        std::fs::remove_file(&zip)?;
        return Err(e);
    }
    println!("{version}\n{} ({:.1} MB)", zip.display(), std::fs::metadata(&zip)?.len() as f64 / 1e6);

    let folder = dist.join(NAME);
    if install(&folder, &files)? {
        println!("{}", folder.display());
    } else {
        println!("The game is running, so {} still has the previous build", folder.display());
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| path.display().to_string())
}

/// Everything in the release.
pub fn files(root: &Path, program: &Path, version: &str) -> Result<Vec<File>> {
    let text = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes();
    let mut files: Vec<File> = vec![
        (format!("{NAME}.exe"), read(program)?),
        ("Licenses.txt".into(), text(&licenses::collect(root)?)),
        ("Read me.txt".into(), text(&READ_ME.replace("{version}", version))),
    ];
    files.push((Pack::FILE.into(), read(&root.join(Pack::FILE))?));
    let mut art =
        std::fs::read_dir(root.join("assets/art"))?.map(|e| Ok(e?.path())).collect::<Result<Vec<PathBuf>>>()?;
    art.sort();
    for path in art {
        let name = path.file_name().context("a file without a name")?.to_string_lossy();
        files.push((format!("assets/art/{name}"), read(&path)?));
    }
    Ok(files)
}

pub fn pack(zip: &Path, files: &[File]) -> Result<()> {
    let mut p = Packer::create(zip)?;
    for (name, bytes) in files {
        let packed = [".png", "sounds.bin"].iter().any(|e| name.to_ascii_lowercase().ends_with(e));
        p.add(&format!("{NAME}/{name}"), bytes, !packed)?;
    }
    p.add_folder(&format!("{NAME}/songs"))?;
    Ok(p.finish()?)
}

/// Puts the files into the folder, over an older build. Songs, exports, scores and settings there stay.
/// Returns false, and changes nothing, while the game runs from it.
pub fn install(folder: &Path, files: &[File]) -> Result<bool> {
    let program = folder.join(format!("{NAME}.exe"));
    // Windows does not allow writing to a running program.
    if program.exists() && std::fs::OpenOptions::new().write(true).open(&program).is_err() {
        return Ok(false);
    }
    for part in REPLACED {
        let old = folder.join("assets").join(part);
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
    }
    std::fs::create_dir_all(folder.join("songs"))?;
    for (name, bytes) in files {
        let to = folder.join(name);
        std::fs::create_dir_all(to.parent().context("a file without a folder")?)?;
        std::fs::write(&to, bytes).with_context(|| to.display().to_string())?;
    }
    Ok(true)
}

/// Date and time of a build, from seconds since 1970. In UTC, so it does not tell the time zone.
pub fn stamp(seconds: u64) -> String {
    let (mut day, minute) = (seconds / 86400, seconds / 60 % 1440);
    let leap = |y: u64| y.is_multiple_of(4) && !y.is_multiple_of(100) || y.is_multiple_of(400);
    let mut year = 1970;
    while day >= 365 + leap(year) as u64 {
        day -= 365 + leap(year) as u64;
        year += 1;
    }
    let mut month = 0;
    let months = [31, 28 + leap(year) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    while day >= months[month] {
        day -= months[month];
        month += 1;
    }
    format!("{year}{:02}{:02}-{:02}{:02}", month + 1, day + 1, minute / 60, minute % 60)
}

/// Builds the game without debug info and local paths. `server` takes the place of GitHub, for `try-update`.
pub fn compile(root: &Path, version: &str, server: Option<&str>) -> Result<PathBuf> {
    let mut flags = vec!["-Ctarget-feature=+crt-static".to_owned(), "-Clink-arg=/PDBALTPATH:%_PDB%".to_owned()];
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".cargo")))
        .context("cargo's folder was not found")?;
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    // rustc uses the last prefix that matches, so the most specific ones go last.
    for (from, to) in [(home, "home"), (Some(root.to_path_buf()), "djclone"), (Some(cargo_home), "cargo")] {
        if let Some(from) = from {
            flags.push(format!("--remap-path-prefix={}={to}", from.display()));
        }
    }
    let target = root.join("target/player");
    let mut command = Command::new("cargo");
    match server {
        Some(address) => command.env("DJC_UPDATE_SERVER", address),
        // Whatever is set here, players only ever get updates from GitHub.
        None => command.env_remove("DJC_UPDATE_SERVER"),
    };
    let done = command
        .args(["build", "--release", "-p", "djc-game", "--target-dir"])
        .arg(&target)
        // Overrides the flags in .cargo/config.toml.
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        // Shown in the game and in the properties of the program.
        .env("DJC_BUILD", version)
        .env("CARGO_PROFILE_RELEASE_DEBUG", "false")
        .env("CARGO_PROFILE_RELEASE_STRIP", "symbols")
        .current_dir(root)
        .status()
        .context("cargo could not be started")?;
    ensure!(done.success(), "the game could not be built");
    Ok(target.join("release/djc-game.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_are_named_by_date() {
        assert_eq!(stamp(0), "19700101-0000");
        assert_eq!(stamp(951_782_400), "20000229-0000");
        assert_eq!(stamp(1_798_761_540), "20261231-2359");
    }

    #[test]
    fn a_new_build_keeps_the_players_files() {
        let folder = std::env::temp_dir().join(format!("djc-dist-{}", std::process::id()));
        let build = |n: &str, sound: &str| -> Vec<File> {
            vec![(format!("{NAME}.exe"), n.into()), (format!("assets/sfx/{sound}.wav"), n.into())]
        };
        assert!(install(&folder, &build("1", "old")).unwrap());
        let own = ["songs/mine.zip", "exports/mine.zip", "userdata/scores.json", "assets/fonts/bold.ttf"];
        for f in own {
            std::fs::create_dir_all(folder.join(f).parent().unwrap()).unwrap();
            std::fs::write(folder.join(f), "mine").unwrap();
        }
        assert!(install(&folder, &build("2", "new")).unwrap());
        for f in own {
            assert_eq!(std::fs::read_to_string(folder.join(f)).unwrap(), "mine");
        }
        assert_eq!(std::fs::read_to_string(folder.join(format!("{NAME}.exe"))).unwrap(), "2");
        assert!(folder.join("assets/sfx/new.wav").exists() && !folder.join("assets/sfx/old.wav").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
