//! The screen shown while the game loads. The graphics card is not ready then, so Windows draws it.

use crate::app::Cx;
use crate::settings::Settings;
use djc_gfx::Renderer;
use djc_platform as platform;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::Instant;
use winit::platform::windows::WindowExtWindows;
use winit::raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use winit::window::Window;

pub const BACKGROUND: u32 = 0x0c080b;

/// One step for the sound, songs and fonts, the others for the graphics.
const STEPS: u32 = 1 + Renderer::STEPS;

/// Size of the picture in units, of which a window is 1200 high, and its distance from the corner.
const SIZE: (f32, f32) = (520.0, 180.0);
const MARGIN: f32 = 48.0;
/// Pixels in the file for each unit.
const DETAIL: f32 = 2.0;
/// Middle and size of the record, in units.
const RECORD: (f32, f32, f32) = (84.0, 96.0, 128.0);
/// Where the bar starts and ends.
const BAR: (f32, f32) = (170.0, 440.0);

/// `assets/art/loading.png`, made by `tools/loading_art.py`: the picture with an empty bar, below it the one with a
/// full bar, and below that the record. Its alpha marks the parts that turn.
struct Art {
    file: image::RgbaImage,
    /// Scaled to the window.
    empty: Vec<[f32; 3]>,
    full: Vec<[f32; 3]>,
    size: (u32, u32),
    window: (u32, u32),
}

impl Art {
    fn load(root: &Path) -> Option<Self> {
        let file = image::open(root.join("assets/art/loading.png")).ok()?.into_rgba8();
        let enough = file.width() as f32 >= SIZE.0 * DETAIL && file.height() as f32 >= 2.0 * SIZE.1 * DETAIL + 256.0;
        enough.then(|| Self { file, empty: vec![], full: vec![], size: (0, 0), window: (0, 0) })
    }

    /// The file at a place in pixels, blended between the four around it.
    fn at(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let pixel = |x: f32, y: f32| {
            let x = (x.max(0.0) as u32).min(self.file.width() - 1);
            let y = (y.max(0.0) as u32).min(self.file.height() - 1);
            self.file.get_pixel(x, y).0
        };
        let around = [
            pixel(x.floor(), y.floor()),
            pixel(x.ceil(), y.floor()),
            pixel(x.floor(), y.ceil()),
            pixel(x.ceil(), y.ceil()),
        ];
        let parts = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
        std::array::from_fn(|i| around.iter().zip(parts).map(|(p, k)| p[i] as f32 * k).sum())
    }

    /// Scales the pictures for a window of this size.
    fn fit(&mut self, window: (u32, u32)) {
        self.window = window;
        let k = window.1 as f32 / 1200.0;
        self.size = ((SIZE.0 * k) as u32, (SIZE.1 * k) as u32);
        let scaled = |top: f32| {
            let step = DETAIL / k;
            (0..self.size.1)
                .flat_map(|y| (0..self.size.0).map(move |x| (x as f32, y as f32)))
                .map(|(x, y)| {
                    // The average of four places, as the file is usually larger.
                    let mut sum = [0.0; 3];
                    for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let c = self.at((x + dx) * step, (y + dy) * step + top);
                        sum = std::array::from_fn(|i| sum[i] + c[i] / 4.0);
                    }
                    sum
                })
                .collect()
        };
        (self.empty, self.full) = (scaled(0.0), scaled(SIZE.1 * DETAIL));
    }

    /// The picture with the bar filled up to `share`, and the record turned by `angle`.
    fn draw(&self, share: f32, angle: f32) -> Vec<u32> {
        let k = self.window.1 as f32 / 1200.0;
        let edge = BAR.0 + (BAR.1 - BAR.0) * share;
        let (sin, cos) = angle.sin_cos();
        let mut out = Vec::with_capacity(self.empty.len());
        for y in 0..self.size.1 {
            // The paint ends ragged, like a brush stroke.
            let ragged = 5.0 * (y as f32 / k * 1.9).sin() + 3.0 * (y as f32 / k * 4.7).sin();
            for x in 0..self.size.0 {
                let i = (y * self.size.0 + x) as usize;
                let (ux, uy) = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
                let painted = (edge + ragged - ux).clamp(0.0, 1.0);
                let mut c: [f32; 3] =
                    std::array::from_fn(|j| self.empty[i][j] + (self.full[i][j] - self.empty[i][j]) * painted);
                let (dx, dy) = (ux - RECORD.0, uy - RECORD.1);
                if dx.abs().max(dy.abs()) < RECORD.2 / 2.0 {
                    let detail = 256.0 / RECORD.2;
                    let place =
                        |x: f32, y: f32| self.at(128.0 + x * detail, 2.0 * SIZE.1 * DETAIL + 128.0 + y * detail);
                    // Alpha is about places, not about what is seen there, so it does not turn.
                    let turns = place(dx, dy)[3] / 255.0;
                    if turns > 0.0 {
                        let seen = place(dx * cos + dy * sin, dy * cos - dx * sin);
                        c = std::array::from_fn(|j| c[j] + (seen[j] - c[j]) * turns);
                    }
                }
                out.push(c.iter().fold(0, |v, &c| v << 8 | (c + 0.5) as u32));
            }
        }
        out
    }
}

/// Winit only gives out the handle on the thread of the window.
#[derive(Clone)]
struct Target(Arc<Window>);

impl HasWindowHandle for Target {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: only used to create a surface, which DirectX and Vulkan allow on any thread. The window lives as
        // long as this.
        unsafe { self.0.window_handle_any_thread() }
    }
}

impl HasDisplayHandle for Target {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// The parts of the game that are being loaded, and the picture shown meanwhile.
pub struct Loading {
    pub window: Arc<Window>,
    handle: isize,
    rest: JoinHandle<anyhow::Result<Cx>>,
    renderer: JoinHandle<anyhow::Result<Renderer>>,
    done: Arc<AtomicU32>,
    art: Option<Art>,
    begun: Instant,
    /// Seconds since `begun` at the last picture.
    time: f32,
    /// How full the bar is drawn. It follows `done` smoothly.
    share: f32,
}

impl Loading {
    pub fn start(
        window: Arc<Window>,
        handle: isize,
        root: PathBuf,
        settings: &Settings,
        chip: Option<(u32, u32)>,
    ) -> anyhow::Result<Self> {
        let done = Arc::new(AtomicU32::new(0));
        let named = |name: &str| std::thread::Builder::new().name(name.into());
        let art = Art::load(&root);
        let (size, sync, count) = (window.inner_size(), settings.sync(), done.clone());
        let target = Target(window.clone());
        let folder = root.join("assets/art");
        let renderer = named("graphics").spawn(move || {
            let step = || _ = count.fetch_add(1, Relaxed);
            Renderer::new(target, (size.width, size.height), sync, chip, &folder, &step)
        })?;
        let count = done.clone();
        let rest = named("loading").spawn(move || {
            let cx = Cx::new(&root, false);
            count.fetch_add(1, Relaxed);
            cx
        })?;
        let mut new = Self { window, handle, rest, renderer, done, art, begun: Instant::now(), time: 0.0, share: 0.0 };
        new.draw(true);
        // From here on it would only flicker.
        platform::set_background(handle, None);
        Ok(new)
    }

    /// Draws the next picture. `whole` if the window lost what was on it.
    pub fn draw(&mut self, whole: bool) {
        let time = self.begun.elapsed().as_secs_f32();
        let dt = time - std::mem::replace(&mut self.time, time);
        let goal = self.done.load(Relaxed) as f32 / STEPS as f32;
        self.share += (goal - self.share).max(0.0) * (1.0 - (-dt * 9.0).exp());
        // Creeps on during long steps.
        self.share = (self.share + 0.03 * dt).min(goal + 0.08).min(1.0).max(self.share);
        let size = self.window.inner_size();
        let size = (size.width, size.height);
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        let Some(art) = &mut self.art else { return };
        let fresh = art.window != size;
        if fresh {
            art.fit(size);
        }
        // One turn takes 1.8 seconds, as at 33 rpm.
        let picture = art.draw(self.share, time * std::f32::consts::TAU / 1.8);
        let margin = (MARGIN * size.1 as f32 / 1200.0) as i32;
        let at = (margin, size.1 as i32 - art.size.1 as i32 - margin);
        if whole || fresh {
            platform::fill(self.handle, BACKGROUND, at, art.size);
        }
        platform::paint(self.handle, at, art.size, &picture);
    }

    pub fn ready(&self) -> bool {
        self.rest.is_finished() && self.renderer.is_finished()
    }

    /// Waits for what is not ready yet.
    pub fn finish(self) -> anyhow::Result<(Arc<Window>, Cx, Renderer)> {
        const CRASHED: &str = "The game could not start. What happened is in userdata\\log.txt.";
        let crashed = |_| anyhow::anyhow!(CRASHED);
        let cx = self.rest.join().map_err(crashed)??;
        let mut renderer = self.renderer.join().map_err(crashed)??;
        // It may have changed since.
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 {
            renderer.resize(size.width, size.height);
        }
        log::info!("loaded in {:.1} s", self.begun.elapsed().as_secs_f32());
        Ok((self.window, cx, renderer))
    }
}
