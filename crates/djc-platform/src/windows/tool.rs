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
