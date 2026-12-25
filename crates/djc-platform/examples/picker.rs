//! Opens the file picker by itself and prints the answer: `cargo run -p djc-platform --example picker`.

use djc_platform::FilePicker;
use std::time::Duration;

fn main() {
    let mut picker = FilePicker::open(0, "DJ Clone picker check", &[("Music", "*.mp3;*.wav")]);
    loop {
        if let Some(answer) = picker.poll() {
            println!("{answer:?}");
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
