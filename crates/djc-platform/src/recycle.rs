use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Moves a file or folder to the Recycle Bin, on its own thread so the game keeps drawing.
pub struct Recycling(Receiver<Result<(), String>>);

impl Recycling {
    pub fn start(path: PathBuf) -> Self {
        Self::run(move || imp::recycle(&path))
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
            Err(TryRecvError::Disconnected) => Some(Err("Windows stopped before it was done".into())),
        }
    }
}

mod imp {
    use super::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::HSTRING;

    struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    pub fn recycle(path: &Path) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(|e| e.message())?;
            let _apartment = Apartment;
            let run = || -> windows::core::Result<bool> {
                let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                // FOF_WANTNUKEWARNING: ask before deleting something for good that the bin cannot hold.
                work.SetOperationFlags(
                    FOF_ALLOWUNDO
                        | FOFX_RECYCLEONDELETE
                        | FOF_NOCONFIRMATION
                        | FOF_WANTNUKEWARNING
                        | FOF_SILENT
                        | FOF_NOERRORUI,
                )?;
                let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_path()), None)?;
                work.DeleteItem(&item, None)?;
                work.PerformOperations()?;
                Ok(work.GetAnyOperationsAborted()?.as_bool())
            };
            let stopped = run().map_err(|e| e.message())?;
            if stopped || path.exists() { Err("something is still using it".into()) } else { Ok(()) }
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
