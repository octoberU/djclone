use std::io;
use std::process::{Command, Stdio};

pub fn open_page(url: &str) -> io::Result<()> {
    let mut child =
        Command::new("xdg-open").arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    // It can stay for as long as the browser is open. Without this it would then remain as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}
