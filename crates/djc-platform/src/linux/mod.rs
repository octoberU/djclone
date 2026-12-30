//! Linux.

mod alert;
mod clipboard;
mod dialog;
mod files;
mod page;
mod paint;
mod recycle;
mod system;
mod tool;
mod web;

pub use alert::alert;
pub use clipboard::{clipboard_text, set_clipboard_text};
pub use dialog::pick;
pub use files::{BIN, allow_start, busy, font, local_data, lock_file};
pub use page::open_page;
pub use paint::{fill, paint, set_background};
pub use recycle::recycle;
pub use system::{Sha256, calm_thread, display_adapter, free_space, graphics_chips};
pub use tool::{Leash, quiet};
pub use web::{Reply, Web};

use std::time::Duration;

/// Seconds on the monotonic clock. ALSA stamps playback positions, and the kernel input events, with the same clock.
pub fn host_time() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // Cannot fail: every kernel has this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}

/// Sleeps to within a fraction of a millisecond, without spinning. For the thread that made it.
pub struct PreciseTimer(());

impl PreciseTimer {
    pub fn new() -> Self {
        // The kernel may wake a thread up to 50 µs late to save power, unless it asks for less.
        unsafe { libc::prctl(libc::PR_SET_TIMERSLACK, 1 as libc::c_ulong) };
        Self(())
    }

    pub fn sleep(&self, seconds: f64) {
        if seconds > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

/// Moves the calling thread ahead of others. Lower is more important. Most systems only allow it to users in the
/// `audio` or `realtime` group, or with a limit for `nice`, so it may do nothing.
fn hurry(nice: i32) {
    unsafe { _ = libc::setpriority(libc::PRIO_PROCESS, 0, nice) };
}

/// Real-time scheduling where the user may have it.
fn real_time(priority: i32) -> bool {
    let how = libc::sched_param { sched_priority: priority };
    unsafe { libc::sched_setscheduler(0, libc::SCHED_RR | libc::SCHED_RESET_ON_FORK, &how) == 0 }
}

pub fn boost_audio_thread() {
    if !real_time(20) {
        hurry(-15);
    }
}

/// For the thread that draws.
pub fn boost_frame_thread() {
    hurry(-5);
}

pub fn boost_input_thread() {
    if !real_time(10) {
        hurry(-10);
    }
}
