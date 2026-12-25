//! Downloads one file. Survives lost connections and closing the game: whatever is on the disk is not fetched again.

use anyhow::{Context, bail};
use djc_platform::{Sha256, Web};
use serde::Deserialize;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// After a power cut the last part of a file can be garbage. It is written out for good in steps of this size, and
/// only whole steps are kept.
const STEP: u64 = 16 << 20;

#[derive(Clone, Debug, Deserialize)]
pub struct File {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Folder it is unpacked into. Installers have none.
    pub to: Option<String>,
    /// Its name there, if that is another one.
    pub rename: Option<String>,
    /// Folders to leave out at the start of the paths in an archive.
    #[serde(default)]
    pub strip: u32,
    /// Only this folder of an archive is needed.
    pub inner: Option<String>,
}

pub enum News {
    /// Bytes of this file that are on the disk.
    Have(u64),
    /// Waiting to try again.
    Offline,
    Checking,
}

/// Returns where the complete, verified file is. `hear` returns false to stop.
pub fn fetch(web: &Web, file: &File, folder: &Path, hear: &mut dyn FnMut(News) -> bool) -> anyhow::Result<PathBuf> {
    let done = folder.join(&file.name);
    if done.metadata().is_ok_and(|m| m.len() == file.size) {
        return Ok(done);
    }
    let part = folder.join(format!("{}.part", file.name));
    let mut out = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part)?;
    let mut have = out.metadata()?.len();
    if have != file.size {
        have = if have > file.size { 0 } else { have - have % STEP };
        out.set_len(have)?;
    }
    let mut wrong = 0;
    let mut wait = 1;
    loop {
        if have == file.size {
            anyhow::ensure!(hear(News::Checking), "Stopped");
            out.sync_data()?;
            if sum(&mut out, hear)? == file.sha256 {
                drop(out);
                std::fs::rename(&part, &done)?;
                return Ok(done);
            }
            wrong += 1;
            log::warn!("{} arrived damaged", file.name);
            anyhow::ensure!(wrong < 2, "{} does not have the expected contents", file.name);
            have = 0;
        }
        out.set_len(have)?;
        out.seek(SeekFrom::Start(have))?;
        anyhow::ensure!(hear(News::Have(have)), "Stopped");
        let before = have;
        if let Err(e) = receive(web, file, &mut out, &mut have, hear)? {
            log::warn!("{}: {e}", file.name);
        }
        if have == file.size {
            continue;
        }
        wait = if have > before { 1 } else { (wait * 2).min(30) };
        let until = Instant::now() + Duration::from_secs(wait);
        while Instant::now() < until {
            anyhow::ensure!(hear(News::Offline), "Stopped");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The inner error is one of the connection, worth another try.
fn receive(
    web: &Web,
    file: &File,
    out: &mut std::fs::File,
    have: &mut u64,
    hear: &mut dyn FnMut(News) -> bool,
) -> anyhow::Result<std::io::Result<()>> {
    let mut reply = match web.get(&file.url, *have) {
        Ok(r) => r,
        Err(e) => return Ok(Err(e)),
    };
    match reply.status {
        206 if reply.from == *have => {}
        // The server cannot continue in the middle.
        200 => {
            *have = 0;
            out.set_len(0)?;
            out.seek(SeekFrom::Start(0))?;
        }
        404 | 410 => bail!("{} is no longer available. A newer version of the game may help", file.name),
        other => return Ok(Err(std::io::Error::other(format!("the server answered {other}")))),
    }
    let mut buffer = vec![0; 256 << 10];
    loop {
        let n = match reply.read(&mut buffer) {
            Ok(0) => return Ok(Ok(())),
            Ok(n) => n,
            Err(e) => return Ok(Err(e)),
        };
        if *have + n as u64 > file.size {
            bail!("{} is not the expected file", file.name);
        }
        out.write_all(&buffer[..n]).context("The download could not be saved")?;
        let steps = *have / STEP;
        *have += n as u64;
        if *have / STEP > steps {
            out.sync_data()?;
        }
        anyhow::ensure!(hear(News::Have(*have)), "Stopped");
    }
}

fn sum(file: &mut std::fs::File, hear: &mut dyn FnMut(News) -> bool) -> anyhow::Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new()?;
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash.finish()?),
            n => hash.add(&buffer[..n])?,
        }
        anyhow::ensure!(hear(News::Checking), "Stopped");
    }
}

#[cfg(all(test, windows))]
pub mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// What a test server does with a request.
    #[derive(Clone, Copy, PartialEq)]
    pub enum Mood {
        Fine,
        /// Closes the connection after this many bytes.
        Drops(usize),
        /// Ignores the wish to continue in the middle.
        Whole,
        Missing,
    }

    /// Serves files by name. Every request takes the next mood, and `Fine` after the last one.
    pub fn serve(files: Vec<(String, Vec<u8>)>, moods: Vec<Mood>) -> (String, Arc<Mutex<Vec<String>>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(vec![]));
        let log = asked.clone();
        std::thread::spawn(move || {
            let mut moods = moods.into_iter();
            for stream in server.incoming() {
                let mut s = stream.unwrap();
                let mut head = [0; 2048];
                let n = s.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..n]).into_owned();
                let name = head.split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_string();
                let from = head.split("bytes=").nth(1).and_then(|r| r.split('-').next()?.parse::<usize>().ok());
                log.lock().unwrap().push(format!("{name} {}", from.unwrap_or(0)));
                let mood = moods.next().unwrap_or(Mood::Fine);
                let Some((_, body)) = files.iter().find(|f| f.0 == name).filter(|_| mood != Mood::Missing) else {
                    _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let from = from.filter(|_| mood != Mood::Whole);
                let rest = &body[from.unwrap_or(0)..];
                let status = match from {
                    Some(f) => format!("206 Partial\r\nContent-Range: bytes {f}-{}/{}", body.len() - 1, body.len()),
                    None => "200 OK".into(),
                };
                let length = rest.len();
                _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                _ = s.write_all(if let Mood::Drops(n) = mood { &rest[..n.min(length)] } else { rest });
            }
        });
        (address, asked)
    }

    pub fn describe(address: &str, name: &str, body: &[u8]) -> File {
        let mut hash = Sha256::new().unwrap();
        hash.add(body).unwrap();
        File {
            name: name.into(),
            url: format!("{address}/{name}"),
            size: body.len() as u64,
            sha256: hash.finish().unwrap(),
            to: None,
            rename: None,
            strip: 0,
            inner: None,
        }
    }

    pub fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djc-{name}-{}", std::process::id()));
        _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn body(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    #[test]
    fn a_lost_connection_continues_where_it_ended() {
        let (dir, data) = (folder("lost"), body(3_000_000));
        let (address, asked) = serve(vec![("a".into(), data.clone())], vec![Mood::Drops(1_000_000), Mood::Fine]);
        let path = fetch(&Web::new().unwrap(), &describe(&address, "a", &data), &dir, &mut |_| true).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), data);
        assert_eq!(*asked.lock().unwrap(), ["a 0", "a 1000000"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closing_the_game_keeps_whole_steps() {
        let step = STEP as usize;
        let (dir, data) = (folder("closed"), body(step * 2 + 500));
        let (address, asked) = serve(vec![("a".into(), data.clone())], vec![Mood::Fine, Mood::Whole]);
        let file = describe(&address, "a", &data);
        let web = Web::new().unwrap();
        let stop = fetch(&web, &file, &dir, &mut |n| !matches!(n, News::Have(b) if b > STEP + 9)).unwrap_err();
        assert_eq!(stop.to_string(), "Stopped");
        // A power cut can leave zeros at the end.
        let part = dir.join("a.part");
        let mut broken = std::fs::read(&part).unwrap();
        broken.resize(step + 400_000, 0);
        broken[step..].fill(0);
        std::fs::write(&part, broken).unwrap();
        // This server cannot continue in the middle, so it starts over instead of mixing up the parts.
        let mut first = None;
        let path = fetch(&web, &file, &dir, &mut |n| {
            if let News::Have(b) = n {
                first.get_or_insert(b);
            }
            true
        })
        .unwrap();
        assert_eq!(first, Some(STEP));
        assert_eq!(std::fs::read(path).unwrap(), data);
        assert_eq!(*asked.lock().unwrap(), ["a 0".to_string(), format!("a {STEP}")]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn wrong_and_missing_files_are_refused() {
        let (dir, data) = (folder("wrong"), body(1000));
        let (address, asked) = serve(vec![("a".into(), data.clone())], vec![Mood::Fine, Mood::Fine, Mood::Missing]);
        let mut file = describe(&address, "a", &data);
        file.sha256 = "00".into();
        let web = Web::new().unwrap();
        let e = fetch(&web, &file, &dir, &mut |_| true).unwrap_err().to_string();
        assert!(e.contains("expected contents"), "{e}");
        assert_eq!(asked.lock().unwrap().len(), 2);
        std::fs::remove_file(dir.join("a.part")).unwrap();
        let e = fetch(&web, &file, &dir, &mut |_| true).unwrap_err().to_string();
        assert!(e.contains("no longer available"), "{e}");
        assert!(!dir.join("a").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
