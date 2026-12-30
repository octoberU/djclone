//! Looks for traces of the person at this computer in files that others will get.

use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

/// Checks everything in the project that `.gitignore` does not leave out.
pub fn project() -> Result<()> {
    let root = std::env::current_dir()?;
    let rules = std::fs::read_to_string(root.join(".gitignore")).context("run this in the project folder")?;
    // Folder rules and their exceptions. Local disc images are skipped in collect().
    let ignored: Vec<PathBuf> = lines(&rules, "/").map(|l| root.join(l.trim_end_matches("/*"))).collect();
    let mut files: Vec<PathBuf> = lines(&rules, "!/").map(|l| root.join(l)).collect();
    collect(&root, &ignored, &mut files)?;
    let private = Private::here(&root);
    let mut bad = vec![];
    for f in &files {
        let name = f.strip_prefix(&root)?.display().to_string();
        if private.found(name.as_bytes()) || private.found(&std::fs::read(f)?) {
            bad.push(name);
        }
    }
    if !bad.is_empty() {
        bail!("your name, computer name or a local path is in:\n{}", bad.join("\n"));
    }
    println!("{} files, no traces of you", files.len());
    Ok(())
}

fn lines<'a>(rules: &'a str, start: &'a str) -> impl Iterator<Item = &'a str> {
    rules.lines().filter_map(move |l| l.trim().strip_prefix(start))
}

fn collect(dir: &Path, ignored: &[PathBuf], files: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(dir)? {
        let path = e?.path();
        if ignored.contains(&path)
            || path.ends_with(".git")
            || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"))
        {
            continue;
        }
        if path.is_dir() { collect(&path, ignored, files)? } else { files.push(path) }
    }
    Ok(())
}

/// The variable with the folder of the user.
pub const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// Byte patterns that identify the person who built the release.
pub struct Private(Vec<Vec<u8>>);

impl Private {
    pub fn here(root: &Path) -> Self {
        let words = ["USERNAME", "COMPUTERNAME", "USERDOMAIN", "USER", "LOGNAME", "HOSTNAME"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            // The computers of GitHub use a word that the game does too.
            .filter(|w| w.len() > 4 && w != "runner");
        // Names of up to 4 letters occur in large files by chance. The path of the user folder covers them.
        let paths = std::env::var(HOME).into_iter().chain([root.display().to_string()]);
        Self::of(words.chain(paths))
    }

    /// Each word in UTF-8 and UTF-16, with both kinds of slashes.
    fn of(words: impl Iterator<Item = String>) -> Self {
        let both = words.flat_map(|w| [w.to_ascii_lowercase(), w.to_ascii_lowercase().replace('\\', "/")]);
        Self(both.flat_map(|w| [w.encode_utf16().flat_map(u16::to_le_bytes).collect(), w.into_bytes()]).collect())
    }

    /// Fails if the contents of a file give the person away.
    pub fn check(&self, name: &str, bytes: &[u8]) -> Result<()> {
        ensure!(!self.found(bytes), "{name} contains your name, computer name or a local path. Do not share it");
        Ok(())
    }

    fn found(&self, bytes: &[u8]) -> bool {
        let bytes = bytes.to_ascii_lowercase();
        self.0.iter().any(|w| {
            let first = w[0];
            let mut from = 0;
            while let Some(i) = bytes[from..].iter().position(|&b| b == first) {
                from += i;
                if bytes[from..].starts_with(w) {
                    return true;
                }
                from += 1;
            }
            false
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_however_they_are_written() {
        let p = Private::of(["Some.One".to_string(), "C:\\Users\\Some.One".into()].into_iter());
        let wide: Vec<u8> = "x some.one".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for bytes in [b"--some.one--".to_vec(), b"c:/users/some.one/.cargo".to_vec(), wide] {
            assert!(p.found(&bytes));
        }
        assert!(!p.found(b"someone else, ssome.on"));
    }
}
