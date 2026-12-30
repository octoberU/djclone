//! Drawing to a window without the graphics card, for the time until that is ready.

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GCLP_HBRBACKGROUND, GetClientRect, SetClassLongPtrW};

fn brush(rgb: u32) -> HBRUSH {
    unsafe { CreateSolidBrush(COLORREF((rgb & 0xff) << 16 | rgb & 0xff00 | rgb >> 16)) }
}

/// The color Windows clears a window with, or `None` to leave it alone. Without one, it opens white.
pub fn set_background(hwnd: isize, rgb: Option<u32>) {
    let brush = rgb.map_or(HBRUSH::default(), brush);
    unsafe {
        let before = SetClassLongPtrW(HWND(hwnd as *mut _), GCLP_HBRBACKGROUND, brush.0 as isize);
        if before != 0 {
            _ = DeleteObject(HBRUSH(before as *mut _).into());
        }
    }
}

/// Fills the window with a color, except for a part that is going to be painted, so that it does not flicker.
pub fn fill(hwnd: isize, rgb: u32, except: (i32, i32), size: (u32, u32)) {
    let window = HWND(hwnd as *mut _);
    unsafe {
        let mut all = RECT::default();
        let (dc, brush) = (GetDC(Some(window)), brush(rgb));
        if GetClientRect(window, &mut all).is_ok() {
            ExcludeClipRect(dc, except.0, except.1, except.0 + size.0 as i32, except.1 + size.1 as i32);
            FillRect(dc, &all, brush);
        }
        _ = DeleteObject(brush.into());
        ReleaseDC(Some(window), dc);
    }
}

/// Copies a picture of 0xRRGGBB pixels to a place in the window.
pub fn paint(hwnd: isize, at: (i32, i32), size: (u32, u32), pixels: &[u32]) {
    assert_eq!(pixels.len(), size.0 as usize * size.1 as usize);
    let window = HWND(hwnd as *mut _);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0 as i32,
            // Negative for rows from top to bottom.
            biHeight: -(size.1 as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(Some(window));
        let (w, h) = (size.0, size.1);
        SetDIBitsToDevice(dc, at.0, at.1, w, h, 0, 0, 0, h, pixels.as_ptr().cast(), &info, DIB_RGB_COLORS);
        ReleaseDC(Some(window), dc);
    }
}
