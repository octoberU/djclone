//! Two versions of the game and a server that takes the place of GitHub, to try the updater from start to end. These
//! builds look for updates on this computer and are of no use to anyone else.

use crate::dist::{File, NAME, compile, files, install, pack, stamp};
use anyhow::{Context, Result, ensure};
use djc_jobs::update::{NAME as UPDATE, PROGRAM};
use djc_platform::Sha256;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ADDRESS: &str = "127.0.0.1:47811";
/// Bytes per second, slow enough to see the download and to cancel it.
const SPEED: usize = 12_000_000;
/// Enough to scroll, with everything the game knows how to show.
const NOTES: &str = "\
Not a real version, only one to **try the updater** with.

## What's new
- Scratches respond faster when changing direction
- Sparks and glow follow the scratch bar
- Imported mixes skip long song intros, which is a line that is long enough to need a second one
  - A point below another one

## What's Changed
* Make scratches respond faster by @someone in https://github.com/octoberU/djclone/pull/3
* Shorten long intros by @someone in https://github.com/octoberU/djclone/pull/4

1. The first of two steps
2. The second one, with a [link](https://github.com/octoberU/djclone) and `code`

**Full Changelog**: https://github.com/octoberU/djclone/compare/v0.0.1...v0.0.2
";

pub fn run() -> Result<()> {
    let root = std::env::current_dir()?;
    ensure!(root.join("assets/art").is_dir(), "run this in the project folder");
    let server = TcpListener::bind(ADDRESS).context("is this already running?")?;
    let folder = root.join("target/update-test");
    let zip = folder.join(format!("{UPDATE}0.0.2.zip"));
    let build = stamp(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs());
    let version = |number: &str| -> Result<Vec<File>> {
        let version = format!("{number} build {build}");
        files(&root, &compile(&root, &version, Some(&format!("http://{ADDRESS}")))?, &version)
    };
    pack(&zip, &version("0.0.2")?)?;
    let game = folder.join(NAME);
    ensure!(install(&game, &version("0.0.1")?)?, "the game is still running from {}", game.display());
    println!("Start {}", game.join(PROGRAM).display());
    serve(&server, &zip)
}

fn serve(server: &TcpListener, zip: &Path) -> Result<()> {
    let zip = std::fs::read(zip)?;
    let mut hash = Sha256::new()?;
    hash.add(&zip)?;
    let release = serde_json::json!({
        "tag_name": "v0.0.2", "draft": false, "prerelease": false, "body": NOTES,
        "assets": [{
            "name": format!("{UPDATE}0.0.2.zip"), "size": zip.len(), "digest": format!("sha256:{}", hash.finish()?),
            "browser_download_url": format!("http://{ADDRESS}/{UPDATE}0.0.2.zip"),
        }],
    });
    let release = serde_json::to_vec(&release)?;
    for stream in server.incoming() {
        let mut stream = stream?;
        let mut head = [0; 4096];
        let n = stream.read(&mut head).unwrap_or(0);
        let head = String::from_utf8_lossy(&head[..n]);
        println!("{}", head.trim_end());
        let body = if head.starts_with("GET /latest ") { &release } else { &zip };
        let start = head.split("bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
        let rest = body.get(start..).unwrap_or_default();
        let status = if start > 0 {
            format!("206 Partial Content\r\nContent-Range: bytes {start}-{}/{}", body.len() - 1, body.len())
        } else {
            "200 OK".into()
        };
        let length = rest.len();
        _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        for part in rest.chunks(SPEED / 20) {
            if stream.write_all(part).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}
