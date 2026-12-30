use std::path::Path;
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
