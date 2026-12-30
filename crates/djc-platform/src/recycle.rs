use crate::os;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Moves a file or folder to the bin, on its own thread so the game keeps drawing.
pub struct Recycling(Receiver<Result<(), String>>);

impl Recycling {
    pub fn start(path: PathBuf) -> Self {
        Self::run(move || os::recycle(&path))
    }

    fn run(work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        _ = std::thread::Builder::new().name("recycle bin".into()).spawn(move || _ = tx.send(work()));
        Self(rx)
    }

    /// `None` while it is not done.
    pub fn poll(&self) -> Option<Result<(), String>> {
        match self.0.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("it stopped before it was done".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    // The tests put nothing into the real bin.

    fn wait(r: &Recycling) -> Result<(), String> {
        (0..2000)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                r.poll()
            })
            .expect("no answer")
    }

    #[test]
    fn what_is_missing_is_an_error_and_so_is_a_crash() {
        assert!(wait(&Recycling::start(std::env::temp_dir().join("djclone-was-never-here"))).is_err());
        assert!(wait(&Recycling::run(|| panic!("on purpose"))).is_err());
    }
}
