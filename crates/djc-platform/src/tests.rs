//! What the game expects of every system.

use super::*;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn the_clock_and_the_timer_agree() {
    let timer = PreciseTimer::new();
    let (start, other) = (host_time(), Instant::now());
    timer.sleep(-1.0);
    timer.sleep(0.02);
    let (slept, real) = (host_time() - start, other.elapsed().as_secs_f64());
    assert!((0.02..0.5).contains(&slept) && (slept - real).abs() < 0.001, "{slept} s, but it was {real} s");
}

#[test]
fn a_locked_file_is_closed_to_others() {
    let path = std::env::temp_dir().join(format!("djclone-lock-{}", std::process::id()));
    let (one, two) = (lock_file(&path, false).unwrap(), lock_file(&path, false).unwrap());
    drop(one);
    assert!(lock_file(&path, true).is_err_and(|e| e.kind() != io::ErrorKind::NotFound));
    drop(two);
    let alone = lock_file(&path, true).unwrap();
    assert!(lock_file(&path, true).is_err() && lock_file(&path, false).is_err());
    drop(alone);
    assert!(lock_file(&path, false).is_ok());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn only_web_pages_are_opened() {
    for bad in ["http://example.com", "file:///etc/passwd", "calc.exe", "--help", ""] {
        assert!(open_page(bad).is_err());
    }
}

#[test]
fn checksums_match_the_standard() {
    let mut hash = Sha256::new().unwrap();
    hash.add(b"a").unwrap();
    hash.add(b"bc").unwrap();
    let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(hash.finish().unwrap(), sum);
}

#[test]
fn free_space_is_known() {
    assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
    assert!(free_space(Path::new("Z:/no/such/folder")).is_none());
}

#[test]
fn what_a_tool_started_ends_with_it() {
    // The shell starts a second program, which keeps the pipe open for as long as it runs.
    let (shell, args) =
        if cfg!(windows) { ("cmd", ["/c", "ping -n 30 127.0.0.1"]) } else { ("sh", ["-c", "sleep 30 & wait"]) };
    let mut tool = Tool::start(Command::new(shell).args(args).stdout(Stdio::piped())).unwrap();
    let mut out = tool.child.stdout.take().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let start = Instant::now();
    drop(tool);
    io::copy(&mut out, &mut io::sink()).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_file_can_be_read_from_the_middle() {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a%2Bb?c=1", server.local_addr().unwrap());
    let asked = std::thread::spawn(move || {
        [("200 OK", "", "hello"), ("206 Partial Content", "Content-Range: bytes 2-4/5\r\n", "llo")].map(
            |(status, range, body)| {
                let (mut s, _) = server.accept().unwrap();
                let mut head = [0; 2048];
                let n = s.read(&mut head).unwrap();
                let length = body.len();
                write!(s, "HTTP/1.1 {status}\r\n{range}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}")
                    .unwrap();
                String::from_utf8_lossy(&head[..n]).into_owned()
            },
        )
    });
    let web = Web::new().unwrap();
    for (from, status, body) in [(0, 200, "hello"), (2, 206, "llo")] {
        let mut reply = web.get(&url, from).unwrap();
        assert_eq!((reply.status, reply.from), (status, from));
        let mut text = String::new();
        reply.read_to_string(&mut text).unwrap();
        assert_eq!(text, body);
    }
    let [first, second] = asked.join().unwrap();
    assert!(first.starts_with("GET /a%2Bb?c=1 "), "{first}");
    // Names of headers can have upper or lower case.
    let [first, second] = [first, second].map(|a| a.to_lowercase());
    assert!(!first.contains("range:") && second.contains("\r\nrange: bytes=2-\r\n"), "{second}");
    assert!(web.get("ftp://127.0.0.1/x", 0).is_err());
}
