//! What the computer has: graphics chips, free space, checksums.

use std::path::{Path, PathBuf};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use windows::core::HSTRING;

#[derive(Clone, Debug)]
pub struct Chip {
    pub name: String,
    /// PCI vendor: 0x10de Nvidia, 0x1002 AMD, 0x8086 Intel.
    pub vendor: u32,
}

/// Every graphics chip, without Windows' software renderer.
pub fn graphics_chips() -> Vec<Chip> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return vec![] };
    (0..)
        .map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok())
        .filter_map(|a| unsafe { a.GetDesc1() }.ok())
        .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
        .map(|d| {
            let name = String::from_utf16_lossy(&d.Description);
            Chip { name: name.trim_end_matches('\0').trim().into(), vendor: d.VendorId }
        })
        .collect()
}

/// Folder and version of an installed program, by its entry in Windows' list of apps.
pub fn installed(app: &str) -> Option<(PathBuf, String)> {
    let key = HSTRING::from(format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{app}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let read = |name: &str| {
            let mut text = [0u16; 1024];
            let mut bytes = size_of_val(&text) as u32;
            let to = Some(text.as_mut_ptr().cast());
            unsafe { RegGetValueW(root, &key, &HSTRING::from(name), RRF_RT_REG_SZ, None, to, Some(&mut bytes)) }
                .ok()
                .ok()?;
            Some(String::from_utf16_lossy(&text[..bytes as usize / 2]).trim_end_matches('\0').to_string())
        };
        Some((read("InstallLocation")?.into(), read("DisplayVersion")?))
    })
}

/// Bytes that can still be written to the drive of a folder. The folder has to exist.
pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// For long work that must not disturb the game: the thread gets the processor and the disk last.
pub fn calm_thread() {
    unsafe { _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

pub struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    pub fn new() -> std::io::Result<Self> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok()? };
        Ok(Self(hash))
    }

    pub fn add(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        unsafe { BCryptHashData(self.0, bytes, 0).ok()? };
        Ok(())
    }

    /// In lower-case hexadecimal.
    pub fn finish(self) -> std::io::Result<String> {
        let mut sum = [0; 32];
        unsafe { BCryptFinishHash(self.0, &mut sum, 0).ok()? };
        Ok(sum.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        unsafe { _ = BCryptDestroyHash(self.0) };
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_the_standard() {
        let mut hash = Sha256::new().unwrap();
        hash.add(b"a").unwrap();
        hash.add(b"bc").unwrap();
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(hash.finish().unwrap(), sum);
    }

    #[test]
    fn free_space_is_known() {
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        assert!(free_space(Path::new("Z:/no/such/folder")).is_none());
    }
}
