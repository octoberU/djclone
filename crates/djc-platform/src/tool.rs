//! Runs other programs in the background, held on a leash so that they never outlive the game.

use crate::os;
use std::io;
use std::process::{Child, Command};

/// A running program. Dropping it kills the program and everything it started.
pub struct Tool {
    pub child: Child,
    _leash: os::Leash,
}

impl Tool {
    /// Starts a program without a window and at a lower priority.
    pub fn start(command: &mut Command) -> io::Result<Self> {
        os::quiet(command);
        let mut child = command.spawn()?;
        match os::Leash::new(&child) {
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
