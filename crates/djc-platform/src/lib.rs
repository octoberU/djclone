//! Everything that calls Windows directly, except audio and input devices.

mod alert;
mod clipboard;
mod dialog;
mod page;
mod paint;
mod recycle;
mod system;
mod tool;
mod web;

mod imp {
    use std::sync::OnceLock;
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::Threading::*;
    use windows::core::{PCWSTR, w};

    fn frequency() -> f64 {
        static F: OnceLock<f64> = OnceLock::new();
        *F.get_or_init(|| {
            let mut f = 0;
            // Cannot fail since Windows XP.
            unsafe { QueryPerformanceFrequency(&mut f).expect("QueryPerformanceFrequency") };
            f as f64
        })
    }

    /// Seconds on the performance counter. WASAPI stamps playback positions with the same clock.
    pub fn host_time() -> f64 {
        let mut c = 0;
        unsafe { QueryPerformanceCounter(&mut c).expect("QueryPerformanceCounter") };
        c as f64 / frequency()
    }

    /// Sleeps to within a fraction of a millisecond, without spinning or raising the system timer rate.
    pub struct PreciseTimer(Option<HANDLE>);

    impl PreciseTimer {
        pub fn new() -> Self {
            let access = TIMER_ALL_ACCESS.0;
            Self(unsafe {
                CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, access).ok()
            })
        }

        pub fn sleep(&self, seconds: f64) {
            if seconds <= 0.0 {
                return;
            }
            let due = -((seconds * 1e7) as i64).max(1);
            unsafe {
                match self.0 {
                    Some(t) if SetWaitableTimer(t, &due, 0, None, None, false).is_ok() => {
                        WaitForSingleObject(t, INFINITE);
                    }
                    _ => std::thread::sleep(std::time::Duration::from_secs_f64(seconds)),
                }
            }
        }
    }

    impl Drop for PreciseTimer {
        fn drop(&mut self) {
            if let Some(t) = self.0 {
                unsafe { _ = CloseHandle(t) };
            }
        }
    }

    /// Registers the calling thread as "Pro Audio" with the multimedia scheduler (MMCSS).
    pub fn boost_audio_thread() {
        let mut index = 0;
        unsafe { _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index) };
    }

    /// For the thread that draws. Also turns off power throttling for the whole process.
    pub fn boost_frame_thread() {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let mut index = 0;
        unsafe {
            _ = SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of_val(&state) as u32,
            );
            _ = AvSetMmThreadCharacteristicsW(w!("Games"), &mut index);
            _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        }
    }

    /// PCI vendor and device id of the graphics chip that drives the display a window is on.
    ///
    /// On laptops with a second, faster chip, drawing there means copying every frame across, which costs more time
    /// than it saves here.
    pub fn display_adapter(hwnd: isize) -> Option<(u32, u32)> {
        unsafe {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of_val(&info) as u32;
            let monitor = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, (&raw mut info).cast()).ok().ok()?;

            // DXGI lists displays under the chip Windows prefers for games, not the one that drives them.
            // QueryDisplayConfig has the real one.
            let (mut paths, mut modes) = (0, 0);
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).ok().ok()?;
            let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
            let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths,
                path.as_mut_ptr(),
                &mut modes,
                mode.as_mut_ptr(),
                None,
            )
            .ok()
            .ok()?;
            let owner = path.iter().take(paths as usize).map(|p| p.sourceInfo).find(|source| {
                let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                name.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of_val(&name) as u32,
                    adapterId: source.adapterId,
                    id: source.id,
                };
                DisplayConfigGetDeviceInfo(&mut name.header) == 0 && name.viewGdiDeviceName == info.szDevice
            })?;
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            (0..)
                .map_while(|i| factory.EnumAdapters1(i).ok())
                .filter_map(|a| a.GetDesc1().ok())
                .find(|d| d.AdapterLuid == owner.adapterId)
                .map(|d| (d.VendorId, d.DeviceId))
        }
    }

    pub fn boost_input_thread() {
        unsafe { _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    }
}

pub use alert::alert;
pub use clipboard::{clipboard_text, set_clipboard_text};
pub use dialog::FilePicker;
pub use imp::*;
pub use page::open_page;
pub use paint::{fill, paint, set_background};
pub use recycle::Recycling;
pub use system::{Chip, Sha256, calm_thread, free_space, graphics_chips, installed};
pub use tool::Tool;
pub use web::{Reply, Web};

impl Default for PreciseTimer {
    fn default() -> Self {
        Self::new()
    }
}
