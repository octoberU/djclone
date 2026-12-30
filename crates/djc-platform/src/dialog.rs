use crate::os;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The file dialog of the system, on its own thread so the game keeps drawing.
pub struct FilePicker {
    /// `None` once the answer was returned.
    answer: Option<Receiver<Option<PathBuf>>>,
}

impl FilePicker {
    /// `owner` is the handle of the game window (0 for none), which is disabled while the dialog is open. `kinds` are
    /// the file types to choose from, as (label, "*.mp3;*.wav").
    pub fn open(owner: isize, title: &str, kinds: &[(&str, &str)]) -> Self {
        let title = title.to_owned();
        let kinds: Vec<_> = kinds.iter().map(|(label, pattern)| (label.to_string(), pattern.to_string())).collect();
        Self::run(move || os::pick(owner, &title, &kinds))
    }

    fn run(pick: impl FnOnce() -> Option<PathBuf> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        // If the thread does not start or panics, `tx` is dropped and `poll` reports a cancel.
        _ = std::thread::Builder::new().name("file picker".into()).spawn(move || _ = tx.send(pick()));
        Self { answer: Some(rx) }
    }

    /// `None` while the dialog is open, `Some(None)` if it was cancelled or could not be shown. Gives the answer once,
    /// then `None` again.
    pub fn poll(&mut self) -> Option<Option<PathBuf>> {
        let answer = match self.answer.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.answer = None;
        Some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // The tests never open the real dialog.

    fn wait(picker: &mut FilePicker) -> Option<PathBuf> {
        (0..1000)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                picker.poll()
            })
            .expect("the picker never answered")
    }

    #[test]
    fn answers_once_and_only_when_closed() {
        let (close, closed) = channel();
        let mut picker = FilePicker::run(move || closed.recv().ok());
        assert_eq!(picker.poll(), None);
        close.send(PathBuf::from("song.mp3")).unwrap();
        assert_eq!(wait(&mut picker), Some("song.mp3".into()));
        assert_eq!(picker.poll(), None);
    }

    #[test]
    fn a_dead_thread_counts_as_cancelled() {
        let mut picker = FilePicker::run(|| panic!("on purpose"));
        assert_eq!(wait(&mut picker), None);
        assert_eq!(picker.poll(), None);
    }
}
