use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

/// Kills the group of processes that the tool started, also if the game crashes.
///
/// A small shell holds the other end of a pipe. When that closes, for whatever reason, it ends the group.
pub struct Leash {
    group: i32,
    guard: Child,
}

impl Leash {
    pub fn new(child: &Child) -> io::Result<Self> {
        // The tool leads its own group, see `quiet`.
        let group = child.id() as i32;
        // Not `kill -9`, which some shells do not understand together with `--`.
        let guard = Command::new("/bin/sh")
            .args(["-c", "read -r _; kill -s KILL -- \"-$1\"", "leash", &group.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        Ok(Self { group, guard })
    }
}

impl Drop for Leash {
    fn drop(&mut self) {
        unsafe { libc::kill(-self.group, libc::SIGKILL) };
        // Not later, when the number may belong to something else.
        _ = self.guard.kill();
        _ = self.guard.wait();
    }
}

/// In a group of its own, and at a lower priority.
pub fn quiet(command: &mut Command) {
    command.process_group(0);
    // SAFETY: only a system call, which is allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 5);
            Ok(())
        })
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    /// As a crash would, the pipe closes without `drop`.
    #[test]
    fn a_crash_ends_the_tools_too() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & wait"]).stdout(Stdio::piped());
        quiet(&mut command);
        let mut child = command.spawn().unwrap();
        let mut leash = Leash::new(&child).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        drop(leash.guard.stdin.take());
        let mut out = child.stdout.take().unwrap();
        out.read_to_end(&mut vec![]).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(!child.wait().unwrap().success());
        leash.guard.wait().unwrap();
        std::mem::forget(leash);
    }
}
