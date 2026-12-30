//! Everything that calls the operating system, except for audio and input devices.
//!
//! `windows` and `linux` have the same functions, and only the one for this system is compiled. What does not depend
//! on the system is in the files next to them.

mod dialog;
mod recycle;
#[cfg(test)]
mod tests;
mod tool;

#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
mod os;

pub use dialog::FilePicker;
#[cfg(windows)]
pub use os::installed;
pub use os::{
    BIN, PreciseTimer, Reply, Sha256, Web, alert, allow_start, boost_audio_thread, boost_frame_thread,
    boost_input_thread, busy, calm_thread, clipboard_text, display_adapter, fill, font, free_space, graphics_chips,
    host_time, local_data, lock_file, paint, set_background, set_clipboard_text,
};
pub use recycle::Recycling;
pub use tool::Tool;

#[derive(Clone, Debug)]
pub struct Chip {
    pub name: String,
    /// PCI vendor: 0x10de Nvidia, 0x1002 AMD, 0x8086 Intel.
    pub vendor: u32,
}

/// Opens a web page in the browser of the player.
pub fn open_page(url: &str) -> std::io::Result<()> {
    // Programs and files would be opened the same way.
    if !url.starts_with("https://") {
        return Err(std::io::Error::other(format!("{url} is not a web page")));
    }
    os::open_page(url)
}

impl Default for PreciseTimer {
    fn default() -> Self {
        Self::new()
    }
}
