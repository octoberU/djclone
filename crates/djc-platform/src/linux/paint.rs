//! Drawing to an X11 window without the graphics card, for the time until that is ready.
//!
//! With Wayland, programs have no window before their first picture, so there is nothing to do.

use std::error::Error;
use std::sync::Mutex;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

static SERVER: Mutex<Option<RustConnection>> = Mutex::new(None);

/// Does something with the window, if there is one. This is only decoration, so errors go to the log.
fn with(window: isize, work: impl FnOnce(&RustConnection, Window) -> Result<(), Box<dyn Error>>) {
    if window == 0 {
        return;
    }
    let mut server = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if server.is_none() {
        *server = x11rb::connect(None).inspect_err(|e| log::warn!("X11: {e}")).ok().map(|(c, _)| c);
    }
    let Some(server) = &*server else { return };
    let done = work(server, window as Window).and_then(|()| server.sync());
    if let Err(e) = done {
        log::warn!("cannot paint the window: {e}");
    }
}

trait Sync {
    fn sync(&self) -> Result<(), Box<dyn Error>>;
}

impl Sync for RustConnection {
    /// Until the picture is there. Also collects the errors of everything before.
    fn sync(&self) -> Result<(), Box<dyn Error>> {
        self.get_input_focus()?.reply()?;
        while let Some(event) = self.poll_for_event()? {
            if let x11rb::protocol::Event::Error(e) = event {
                return Err(format!("{:?} in {:?}", e.error_kind, e.request_name).into());
            }
        }
        Ok(())
    }
}

/// The color a window is cleared with, or `None` to leave it alone. Without one, it opens with random contents.
pub fn set_background(window: isize, rgb: Option<u32>) {
    with(window, |server, window| {
        let look = ChangeWindowAttributesAux::new();
        let look = match rgb {
            Some(rgb) => look.background_pixel(opaque(rgb)),
            None => look.background_pixmap(x11rb::NONE),
        };
        server.change_window_attributes(window, &look)?;
        Ok(())
    });
}

/// For windows that have an alpha channel. Others ignore the highest byte.
fn opaque(rgb: u32) -> u32 {
    rgb | 0xff00_0000
}

/// Fills the window with a color, except for a part that is going to be painted, so that it does not flicker.
pub fn fill(window: isize, rgb: u32, except: (i32, i32), size: (u32, u32)) {
    with(window, |server, window| {
        let all = server.get_geometry(window)?.reply()?;
        let around = around((all.width as i32, all.height as i32), except, (size.0 as i32, size.1 as i32));
        let pen = server.generate_id()?;
        server.create_gc(pen, window, &CreateGCAux::new().foreground(opaque(rgb)))?;
        server.poly_fill_rectangle(window, pen, &around)?;
        server.free_gc(pen)?;
        Ok(())
    });
}

/// The parts above, below, left and right of the exception.
fn around((w, h): (i32, i32), at: (i32, i32), size: (i32, i32)) -> Vec<Rectangle> {
    let (left, top) = (at.0.clamp(0, w), at.1.clamp(0, h));
    let (right, bottom) = ((at.0 + size.0).clamp(left, w), (at.1 + size.1).clamp(top, h));
    let parts = [(0, 0, w, top), (0, bottom, w, h), (0, top, left, bottom), (right, top, w, bottom)];
    parts
        .into_iter()
        .filter(|(x, y, to_x, to_y)| to_x > x && to_y > y)
        .map(|(x, y, to_x, to_y)| Rectangle {
            x: x as i16,
            y: y as i16,
            width: (to_x - x) as u16,
            height: (to_y - y) as u16,
        })
        .collect()
}

/// Copies a picture of 0xRRGGBB pixels to a place in the window.
pub fn paint(window: isize, at: (i32, i32), size: (u32, u32), pixels: &[u32]) {
    assert_eq!(pixels.len(), size.0 as usize * size.1 as usize);
    with(window, |server, window| {
        let depth = server.get_geometry(window)?.reply()?.depth;
        if !matches!(depth, 24 | 32) || pixels.is_empty() {
            return Ok(());
        }
        let pen = server.generate_id()?;
        server.create_gc(pen, window, &CreateGCAux::new())?;
        let little = server.setup().image_byte_order == ImageOrder::LSB_FIRST;
        let row = size.0 as usize;
        // A request has a largest size, and its own fields need a few bytes of it.
        let rows = ((server.maximum_request_bytes() - 64) / (row * 4)).clamp(1, size.1 as usize);
        for (i, part) in pixels.chunks(rows * row).enumerate() {
            let bytes = |p: &u32| if little { opaque(*p).to_le_bytes() } else { opaque(*p).to_be_bytes() };
            let data: Vec<u8> = part.iter().flat_map(bytes).collect();
            let (x, y) = (at.0 as i16, (at.1 + (i * rows) as i32) as i16);
            let height = (part.len() / row) as u16;
            server.put_image(ImageFormat::Z_PIXMAP, window, pen, row as u16, height, x, y, 0, depth, &data)?;
        }
        server.free_gc(pen)?;
        Ok(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_but_the_exception_is_filled() {
        for (at, size) in
            [((3, 2), (4, 5)), ((-2, -2), (5, 5)), ((8, 8), (9, 9)), ((0, 0), (10, 10)), ((20, 20), (1, 1))]
        {
            let parts = around((10, 10), at, size);
            for (x, y) in (0..10).flat_map(|x| (0..10).map(move |y| (x, y))) {
                let hit = parts.iter().filter(|r| {
                    let (left, top) = (r.x as i32, r.y as i32);
                    (left..left + r.width as i32).contains(&x) && (top..top + r.height as i32).contains(&y)
                });
                let inside = (at.0..at.0 + size.0).contains(&x) && (at.1..at.1 + size.1).contains(&y);
                assert_eq!(hit.count(), usize::from(!inside), "{x} {y} around {at:?}");
            }
        }
    }
}
