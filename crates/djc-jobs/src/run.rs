use crate::Progress;
use anyhow::{Context, bail};
use djc_platform::Tool;
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

const LOOK: Duration = Duration::from_millis(50);
/// Last lines of output to keep, for error messages.
const KEEP: usize = 30;

/// The tools use most of the graphics memory, so only one runs at a time.
pub fn wait_for_turn(progress: &Progress) -> anyhow::Result<MutexGuard<'static, ()>> {
    static TURN: Mutex<()> = Mutex::new(());
    loop {
        match TURN.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(e)) => return Ok(e.into_inner()),
            Err(TryLockError::WouldBlock) => {
                progress.check()?;
                progress.stage("Waiting for its turn");
                std::thread::sleep(LOOK);
            }
        }
    }
}

/// Runs to the end, or until cancelled. `hear` gets every line of output, and `None` every `LOOK` without one.
pub fn run(command: &mut Command, progress: &Progress, mut hear: impl FnMut(Option<&str>)) -> anyhow::Result<()> {
    progress.check()?;
    let name = command.get_program().to_string_lossy().into_owned();
    let mut tool = Tool::start(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))
        .with_context(|| format!("{name} could not be started"))?;
    let (tx, rx) = channel();
    let readers = [
        listen(tool.child.stdout.take().context("no output")?, tx.clone()),
        listen(tool.child.stderr.take().context("no output")?, tx),
    ];
    let mut last = VecDeque::new();
    loop {
        // On every turn, also for a program that prints all the time.
        progress.check()?;
        match rx.recv_timeout(LOOK) {
            Ok(line) => {
                hear(Some(&line));
                if last.len() == KEEP {
                    last.pop_front();
                }
                last.push_back(line);
            }
            Err(RecvTimeoutError::Timeout) => hear(None),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let status = loop {
        progress.check()?;
        match tool.child.try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(LOOK),
        }
    };
    for r in readers {
        _ = r.join();
    }
    if !status.success() {
        let lines: Vec<String> = last.into();
        log::warn!("{name} ended with {status}:\n{}", lines.join("\n"));
        bail!("{}", reason(&lines).unwrap_or_else(|| format!("The program ended with {status}")));
    }
    Ok(())
}

fn listen(mut from: impl Read + Send + 'static, to: Sender<String>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let (mut line, mut buffer) = (vec![], [0; 4096]);
        while let Ok(n @ 1..) = from.read(&mut buffer) {
            for &b in &buffer[..n] {
                // Progress bars end their lines with \r.
                if matches!(b, b'\n' | b'\r') {
                    let text = String::from_utf8_lossy(&std::mem::take(&mut line)).trim().to_string();
                    if !text.is_empty() && to.send(text).is_err() {
                        return;
                    }
                } else {
                    line.push(b);
                }
            }
        }
        if !line.is_empty() {
            _ = to.send(String::from_utf8_lossy(&line).trim().to_string());
        }
    })
}

/// Picks the most useful line for an error message.
fn reason(lines: &[String]) -> Option<String> {
    if lines.iter().any(|l| l.to_lowercase().contains("out of memory")) {
        return Some("The graphics card has too little free memory. Close other programs and try again".into());
    }
    let telling = lines.iter().rev().find(|l| l.to_lowercase().contains("error"));
    telling.or(lines.last()).map(|l| l.chars().take(200).collect())
}

/// 42 from a tqdm bar like ` 42%|####   | 21/50`.
pub fn percent(line: &str) -> Option<f32> {
    let (before, _) = line.split_once("%|")?;
    before.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// Made-up progress for a tool that reports none. Approaches 1; `usual` is how long it normally takes.
pub fn guess(seconds: f32, usual: f32) -> f32 {
    1.0 - (-1.6 * seconds / usual).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Job;
    use std::time::Instant;

    fn shell(windows: &str, others: &str) -> Command {
        let (shell, args) = if cfg!(windows) { ("cmd", ["/c", windows]) } else { ("sh", ["-c", others]) };
        let mut c = Command::new(shell);
        c.args(args);
        c
    }

    #[test]
    fn output_is_heard_and_failures_are_explained() {
        let mut heard = vec![];
        let mut both = shell("echo one& echo two>&2", "echo one; echo two >&2");
        run(&mut both, &Progress::default(), |l| heard.extend(l.map(String::from))).unwrap();
        heard.sort();
        assert_eq!(heard, ["one", "two"]);
        let mut fails =
            shell("echo Error: no such song& echo bye& exit 3", "echo Error: no such song; echo bye; exit 3");
        let e = run(&mut fails, &Progress::default(), |_| {}).unwrap_err();
        assert_eq!(e.to_string(), "Error: no such song");
        assert!(
            run(&mut Command::new("djc-no-such-program"), &Progress::default(), |_| {})
                .unwrap_err()
                .to_string()
                .contains("could not be started")
        );
    }

    #[test]
    fn cancelling_ends_the_program() {
        let (tx, rx) = channel();
        let job = Job::start(move |p| {
            let start = Instant::now();
            let r = run(&mut shell("ping -n 30 127.0.0.1", "sleep 30; true"), p, |_| {});
            _ = tx.send((start.elapsed(), r.is_err()));
            r
        });
        std::thread::sleep(Duration::from_millis(400));
        drop(job);
        let (took, failed) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(failed && took < Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn progress_bars_are_read() {
        assert_eq!(percent("Generating:  42%|####      | 21/50 [00:10<00:14]"), Some(42.0));
        assert_eq!(percent("100%|####| 5/5"), Some(100.0));
        assert_eq!(percent("loaded 42% of it"), None);
        assert!(guess(0.0, 60.0) == 0.0 && guess(60.0, 60.0) > 0.7 && guess(600.0, 60.0) <= 1.0);
    }
}
