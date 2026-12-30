//! Collects the licenses of the libraries in the game. Most of them have to come with every copy.

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const OURS: &str = include_str!("../../../LICENSE");
const TARGET: &str = if cfg!(windows) { "x86_64-pc-windows-msvc" } else { "x86_64-unknown-linux-gnu" };
const MIT: &str = include_str!("../player/MIT.txt");
const KEYSH: &str = include_str!("../player/keysh.txt");

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    manifest_path: PathBuf,
    /// Not set for our own crates.
    source: Option<String>,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    pkg: String,
    dep_kinds: Vec<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    /// Not set for normal dependencies, the ones that end up in the program.
    kind: Option<String>,
}

pub fn collect(root: &Path) -> Result<String> {
    let out = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET])
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output()
        .context("cargo could not be started")?;
    ensure!(out.status.success(), "cargo could not list the libraries");
    let data: Metadata = serde_json::from_slice(&out.stdout)?;
    // Libraries with the same text are listed together.
    let mut texts: BTreeMap<String, Vec<&Package>> = BTreeMap::new();
    let used = used(&data, "djc-game")?;
    for p in &used {
        for text in texts_of(p)? {
            texts.entry(text).or_default().push(p);
        }
    }
    let mut groups: Vec<_> = texts.into_iter().collect();
    groups.sort_by_key(|(_, p)| (std::cmp::Reverse(p.len()), p[0].name.clone()));

    let mut all = format!(
        "DJ CLONE\n\n{OURS}\nThis does not cover the sounds and the music in assets/sounds.bin. Some are made from recordings of\n\
         OpenTracks (formerly DOVA-SYNDROME, https://opentracks.com). Do not extract them or use them outside the game.\n\n\n\
         LIBRARIES\n\nDJ Clone uses these open source libraries, and the Rust standard library.\n\n"
    );
    for p in &used {
        let license = p.license.as_deref().unwrap_or("see below");
        let home = p.repository.as_deref().unwrap_or("https://crates.io");
        all += &format!("{} {} ({license})\n  {home}\n", p.name, p.version);
    }
    all += "\nThe source code of every library is at the address next to it, and at https://crates.io.\n";
    all += &format!("\n\n{}\nkeysh\n\n{}\n", "=".repeat(80), tidy(KEYSH));
    for (text, packages) in groups {
        let names: Vec<_> = packages.iter().map(|p| p.name.as_str()).collect();
        all += &format!("\n\n{}\n{}\n\n{text}\n", "=".repeat(80), names.join(", "));
    }
    Ok(all)
}

/// The libraries that end up in `program`, by name.
fn used<'a>(data: &'a Metadata, program: &str) -> Result<Vec<&'a Package>> {
    let packages: HashMap<_, _> = data.packages.iter().map(|p| (&p.id, p)).collect();
    let nodes: HashMap<_, _> = data.resolve.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut open = vec![&data.packages.iter().find(|p| p.name == program).context("the game is missing")?.id];
    let mut seen = HashSet::new();
    while let Some(id) = open.pop() {
        if seen.insert(id) {
            let deps = &nodes.get(id).context("an unknown library")?.deps;
            open.extend(deps.iter().filter(|d| d.dep_kinds.iter().any(|k| k.kind.is_none())).map(|d| &d.pkg));
        }
    }
    let mut used: Vec<_> = seen.into_iter().map(|id| packages[id]).filter(|p| p.source.is_some()).collect();
    used.sort_by_key(|p| (&p.name, &p.version));
    Ok(used)
}

fn texts_of(p: &Package) -> Result<Vec<String>> {
    let folder = p.manifest_path.parent().context("a library without a folder")?;
    let mut files = vec![];
    for e in std::fs::read_dir(folder)? {
        let path = e?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_uppercase();
        if path.is_file() && ["LICENSE", "LICENCE", "COPYING", "NOTICE"].iter().any(|k| name.contains(k)) {
            files.push((name, path));
        }
    }
    files.sort();
    let license = p.license.as_deref().unwrap_or_default();
    // Where there is a choice, take the shortest one.
    let choice = license.contains(" OR ") || license.contains('/');
    if choice && !license.contains(" AND ") && files.iter().any(|f| f.0.contains("MIT")) {
        files.retain(|f| f.0.contains("MIT"));
    }
    if files.is_empty() {
        return Ok(vec![standard(p, license)?]);
    }
    files.iter().map(|(_, f)| Ok(tidy(&String::from_utf8_lossy(&std::fs::read(f)?)))).collect()
}

/// For the few libraries that name a license but do not include its text.
fn standard(p: &Package, license: &str) -> Result<String> {
    if license.contains("MIT") {
        return Ok(tidy(&MIT.replace("{name}", &p.name)));
    }
    ensure!(license == "Apache-2.0", "{} has no license text ({license})", p.name);
    Ok("Licensed under the Apache License, Version 2.0: https://www.apache.org/licenses/LICENSE-2.0\n\
        The full text is also in this file, with other libraries."
        .into())
}

/// The same text often differs only in line ends and trailing space.
fn tidy(text: &str) -> String {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim_matches('\n')
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_libraries_in_the_program_are_listed() {
        let package = |id: &str, source: &str| {
            format!(r#"{{"id":"{id}","name":"{id}","version":"1.0.0","manifest_path":"x","source":{source}}}"#)
        };
        let json = format!(
            r#"{{"packages":[{},{},{},{}],"resolve":{{"nodes":[
                {{"id":"game","deps":[{{"pkg":"own","dep_kinds":[{{"kind":null}}]}},
                                      {{"pkg":"test","dep_kinds":[{{"kind":"dev"}}]}}]}},
                {{"id":"own","deps":[{{"pkg":"lib","dep_kinds":[{{"kind":"build"}},{{"kind":null}}]}}]}},
                {{"id":"lib","deps":[]}},{{"id":"test","deps":[]}}]}}}}"#,
            package("game", "null"),
            package("own", "null"),
            package("lib", "\"crates.io\""),
            package("test", "\"crates.io\""),
        );
        let data: Metadata = serde_json::from_str(&json).unwrap();
        let names: Vec<_> = used(&data, "game").unwrap().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["lib"]);
    }
}
