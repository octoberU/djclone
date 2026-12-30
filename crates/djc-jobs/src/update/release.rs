//! What GitHub says about the newest release.

use crate::fetch::File;
use anyhow::{Context, ensure};
use djc_platform::Web;
use serde::Deserialize;
use std::io::Read;

/// Only for `djc-tools try-update`, which builds a game that asks this computer instead of GitHub. `djc-tools dist`
/// makes sure that it is not set, and a finished game cannot be pointed anywhere else.
const TEST_SERVER: Option<&str> = option_env!("DJC_UPDATE_SERVER");
const LATEST: &str = "https://api.github.com/repos/octoberU/djclone/releases/latest";
const DOWNLOADS: &str = "https://github.com/octoberU/djclone/releases/download/";
/// For downloads by hand.
pub const PAGE: &str = "https://github.com/octoberU/djclone/releases/latest";
/// How the zip for this system ends. A release has one for every system.
const ENDING: &str = if cfg!(windows) { "-Windows.zip" } else { "-Linux.zip" };
/// Bytes of an answer. A usual one has a few thousand.
const LONGEST: u64 = 4 << 20;
/// Bytes of the zip. It has about 45 million.
const LARGEST: u64 = 500_000_000;

pub type Version = [u32; 3];

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    /// What the release says about itself, in Markdown. May be empty.
    pub notes: String,
    /// Missing if the game cannot check or use it. The player can still get it from the page.
    pub(super) package: Option<File>,
}

impl Release {
    pub fn name(&self) -> String {
        self.version.map(|n| n.to_string()).join(".")
    }

    /// For captures.
    pub fn pretend(version: Version, notes: &str) -> Self {
        Self { version, notes: notes.into(), package: None }
    }
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    /// Null if nothing was written.
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// Such as `sha256:…`. GitHub works it out when the file is uploaded.
    digest: Option<String>,
    browser_download_url: String,
}

/// What the zip with a version is called. Only the one for Windows starts with `DJ-Clone-`: versions up to 0.2.1 refuse
/// a release with two of those.
pub fn file_name(version: &str) -> String {
    format!("{}-{version}{ENDING}", if cfg!(windows) { "DJ-Clone" } else { "DJClone" })
}

/// The number in `0.1.0 build 20261225-0021`, or in a tag without its `v`. Nothing for versions like `1.0.0-beta`.
pub fn version(text: &str) -> Option<Version> {
    let mut parts = text.split(' ').next()?.split('.').map(|p| {
        let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| p.parse().ok()).flatten()
    });
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

/// The newest release, if there is one for players.
pub(super) fn latest(web: &Web) -> anyhow::Result<Option<Release>> {
    let (address, downloads) = match TEST_SERVER {
        Some(server) => (format!("{server}/latest"), format!("{server}/")),
        None => (LATEST.into(), DOWNLOADS.into()),
    };
    let reply = web.get(&address, 0)?;
    match reply.status {
        200 => {}
        404 => return Ok(None),
        other => anyhow::bail!("the server answered {other}"),
    }
    let mut text = vec![];
    reply.take(LONGEST).read_to_end(&mut text)?;
    read(&text, &downloads)
}

fn read(text: &[u8], downloads: &str) -> anyhow::Result<Option<Release>> {
    let answer: Answer = serde_json::from_slice(text)?;
    if answer.draft || answer.prerelease {
        return Ok(None);
    }
    let version = answer.tag_name.strip_prefix('v').and_then(version);
    let version = version.with_context(|| format!("{} is not a version", answer.tag_name))?;
    let mut zips = answer.assets.into_iter().filter(|a| a.name.ends_with(ENDING));
    // The build adds it a while after a release that was made by hand.
    let zip = zips.next().context("the release has no zip file yet")?;
    ensure!(zips.next().is_none(), "the release has more than one zip file");
    let package = package(version, zip, downloads).inspect_err(|e| log::warn!("the new version: {e:#}")).ok();
    Ok(Some(Release { version, notes: answer.body.unwrap_or_default(), package }))
}

fn package(version: Version, zip: Asset, downloads: &str) -> anyhow::Result<File> {
    let sum = zip.digest.context("there is no checksum")?;
    let sum = sum.strip_prefix("sha256:").context("the checksum is of an unknown kind")?.to_ascii_lowercase();
    ensure!(sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()), "the checksum is damaged");
    ensure!((1..=LARGEST).contains(&zip.size), "the zip file has {} bytes", zip.size);
    ensure!(zip.browser_download_url.starts_with(downloads), "the zip file is somewhere else");
    Ok(File {
        // Not the name from the answer, as this becomes a path.
        name: format!("{}.zip", version.map(|n| n.to_string()).join(".")),
        url: zip.browser_download_url,
        size: zip.size,
        sha256: sum,
        to: None,
        rename: None,
        strip: 0,
        inner: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        assert_eq!(version("0.1.0 build 20261225-0021"), Some([0, 1, 0]));
        assert_eq!(version("0.1.0"), version("0.1.0 build 20270101-0000"));
        assert!(version("0.10.0") > version("0.9.9") && version("1.0.0") > version("0.99.99"));
        for odd in ["", "1", "1.2", "1.2.3.4", "1.2.3-beta", "1.2.x", "v1.2.3", "+1.2.3", "1..3", "9999999999.0.0"] {
            assert_eq!(version(odd), None, "{odd}");
        }
    }

    fn answer(change: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
        let mut v = serde_json::json!({
            "tag_name": "v0.2.0", "draft": false, "prerelease": false, "name": "DJ Clone", "body": null,
            "assets": [{
                "name": file_name("0.2.0"), "size": 45_000_000, "state": "uploaded",
                "digest": format!("sha256:{}", "aB".repeat(32)),
                "browser_download_url": format!("{DOWNLOADS}v0.2.0/{}", file_name("0.2.0")),
            }],
        });
        change(&mut v);
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn the_answer_of_github_is_understood() {
        let found = read(&answer(|_| {}), DOWNLOADS).unwrap().unwrap();
        assert_eq!((found.version, found.name().as_str()), ([0, 2, 0], "0.2.0"));
        let file = found.package.unwrap();
        assert_eq!((file.name.as_str(), file.size, file.sha256), ("0.2.0.zip", 45_000_000, "ab".repeat(32)));
        assert!(file.url.ends_with(&file_name("0.2.0")));
        assert_eq!(file_name("0.2.0").starts_with("DJ-Clone-"), cfg!(windows), "older versions take only this one");
    }

    #[test]
    fn a_release_can_have_files_for_other_systems() {
        let more = answer(|v| {
            let here = v["assets"][0].clone();
            for name in ["DJ-Clone-0.2.0-Windows.zip", "DJClone-0.2.0-Linux.zip", "DJClone-0.2.0-Mac.zip"] {
                let mut other = here.clone();
                (other["name"], other["size"]) = (name.into(), 1.into());
                if other["name"] != here["name"] {
                    v["assets"].as_array_mut().unwrap().insert(0, other);
                }
            }
            assert_eq!(v["assets"].as_array().unwrap().len(), 3);
        });
        assert_eq!(read(&more, DOWNLOADS).unwrap().unwrap().package.unwrap().size, 45_000_000);
    }

    #[test]
    fn notes_are_optional() {
        let notes = |change: fn(&mut serde_json::Value)| read(&answer(change), DOWNLOADS).unwrap().unwrap().notes;
        assert_eq!(notes(|v| v["body"] = "- Faster\r\n- Louder".into()), "- Faster\r\n- Louder");
        assert_eq!(notes(|_| {}), "");
        assert_eq!(notes(|v| _ = v.as_object_mut().unwrap().remove("body")), "");
    }

    #[test]
    fn drafts_and_odd_answers_are_no_update() {
        for flag in ["draft", "prerelease"] {
            assert!(read(&answer(|v| v[flag] = true.into()), DOWNLOADS).unwrap().is_none());
        }
        let bad: [fn(&mut serde_json::Value); 4] = [
            |v| v["tag_name"] = "nightly".into(),
            |v| v["assets"] = serde_json::json!([]),
            |v| v["assets"][0]["name"] = "source.zip".into(),
            |v| {
                let zip = v["assets"][0].clone();
                v["assets"].as_array_mut().unwrap().push(zip);
            },
        ];
        for change in bad {
            assert!(read(&answer(change), DOWNLOADS).is_err());
        }
        for text in ["", "<html>", "{}", "[]"] {
            assert!(read(text.as_bytes(), DOWNLOADS).is_err());
        }
    }

    #[test]
    fn what_cannot_be_checked_is_not_downloaded() {
        let bad: [fn(&mut serde_json::Value); 6] = [
            |a| a["digest"] = serde_json::Value::Null,
            |a| a["digest"] = "sha512:00".into(),
            |a| a["digest"] = "sha256:00".into(),
            |a| a["size"] = 0.into(),
            |a| a["size"] = (LARGEST + 1).into(),
            |a| a["browser_download_url"] = "https://github.com/someone/else/releases/download/x.zip".into(),
        ];
        for change in bad {
            let found = read(&answer(|v| change(&mut v["assets"][0])), DOWNLOADS).unwrap().unwrap();
            assert!(found.package.is_none(), "the player hears of it, but gets it from the page");
        }
    }
}
