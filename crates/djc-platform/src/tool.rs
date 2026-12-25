//! Runs other programs in the background, tied to a job object so that they never outlive the game.

use std::io;
use std::process::{Child, Command};

/// A running program. Dropping it kills the program and everything it started.
pub struct Tool {
    pub child: Child,
    _leash: imp::Leash,
}

impl Tool {
    /// Starts a program without a window and at a lower priority.
    pub fn start(command: &mut Command) -> io::Result<Self> {
        imp::quiet(command);
        let mut child = command.spawn()?;
        match imp::Leash::new(&child) {
            Ok(leash) => Ok(Self { child, _leash: leash }),
            Err(e) => {
                _ = child.kill();
                Err(e)
            }
        }
    }
}

impl Drop for Tool {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
    }
}

mod imp {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::*;
    use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
    use windows::core::PCWSTR;

    /// Job object. Windows kills everything in it when the last handle closes, which also happens if the game crashes.
    pub struct Leash(HANDLE);

    // SAFETY: the handle is only ever closed, which any thread may do.
    unsafe impl Send for Leash {}

    impl Leash {
        pub fn new(child: &Child) -> io::Result<Self> {
            unsafe {
                let leash = Self(CreateJobObjectW(None, PCWSTR::null())?);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    leash.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                )?;
                AssignProcessToJobObject(leash.0, HANDLE(child.as_raw_handle()))?;
                Ok(leash)
            }
        }
    }

    impl Drop for Leash {
        fn drop(&mut self) {
            unsafe { _ = CloseHandle(self.0) };
        }
    }

    pub fn quiet(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    #[test]
    fn what_a_tool_started_ends_with_it() {
        // cmd starts ping, which keeps the pipe open for as long as it runs.
        let mut tool =
            Tool::start(Command::new("cmd").args(["/c", "ping -n 30 127.0.0.1"]).stdout(Stdio::piped())).unwrap();
        let mut out = tool.child.stdout.take().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let start = Instant::now();
        drop(tool);
        io::copy(&mut out, &mut io::sink()).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
