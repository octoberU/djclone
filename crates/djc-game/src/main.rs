//! Command line, window and event loop.
// Only debug builds have a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod capture;
mod highway;
mod hud;
mod knob;
mod loading;
mod look;
mod pads;
mod rub;
mod screens;
mod settings;
mod sfx;
mod shell;
mod street;
mod theme;
mod tower;
mod tune;
mod widgets;
mod window_input;

use anyhow::Context;
use app::{App, Cx};
use djc_gfx::Renderer;
use djc_ui::{Canvas, vec2};
use loading::Loading;
use settings::Settings;
use shell::handle;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents};
use winit::window::{Fullscreen, Window, WindowId};

/// `djc-tools dist` adds the date, so that builds can be told apart.
pub const VERSION: &str = match option_env!("DJC_BUILD") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Made by `djc-tools dist`. Other builds do not update themselves.
pub const FOR_PLAYERS: bool = option_env!("DJC_BUILD").is_some();

const HELP: &str = "djc-game [--root DIR] [--demo SONG] [--windowed] [--capture OUT_DIR [NAME...]]
  --root DIR       folder with assets/, songs/ and userdata/ (default: the program's, or one above it)
  --demo SONG      start with the game playing one song by itself (SONG is its folder name)
  --windowed       start in a window, whatever the settings say
  --capture OUT    save still pictures of screens instead of starting the game
                   (NAME filters them, for example: menu songs play)
DJC_DISCS=DIR in the environment looks for disc images there, not beside the program.";

/// The folder with `assets/`: that of the program, or one above it.
fn find_root() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let found = exe.ancestors().skip(1).find(|d| d.join("assets").is_dir());
    // Explorer can start a program from inside a zip file, but then unpacks only the program.
    Ok(found.context("The assets folder is missing. If you opened the game from inside the zip file, unpack the whole zip first.")?.into())
}

/// Creates the folders for songs and settings, and the log file.
fn prepare(root: &Path) -> anyhow::Result<File> {
    for name in ["songs", "userdata"] {
        std::fs::create_dir_all(root.join(name))?;
    }
    let log = root.join("userdata/log.txt");
    // Keeps the log of a crash for one more start.
    _ = std::fs::rename(&log, log.with_file_name("log-previous.txt"));
    Ok(File::create(log)?)
}

/// Logs to the console, or to a file in release builds, which have none.
fn start_log(file: Option<File>) {
    let mut log =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,djc=info,wgpu_hal=error"));
    if let Some(file) = file {
        log.target(env_logger::Target::Pipe(Box::new(file)));
    }
    _ = log.try_init();
}

/// Release builds have no console, so a crash would only close the window.
fn show_crashes() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        before(info);
        if std::thread::current().name() == Some("main") {
            djc_platform::alert("DJ Clone", &format!("The game has crashed. What happened is in {}.", shell::LOG));
        }
    }));
}

struct Game {
    app: App,
    canvas: Canvas,
    /// The setting as it was applied last.
    fullscreen: bool,
    window: Option<(Arc<Window>, Renderer)>,
    input: window_input::WindowInput,
    error: Option<anyhow::Error>,
    pace: Pace,
}

/// Frame timing, logged every few seconds with `RUST_LOG=djc=debug`.
#[derive(Default)]
struct Pace {
    last: Option<std::time::Instant>,
    frames: Vec<f32>,
    /// Milliseconds to run the game and lay out each frame.
    build: Vec<f32>,
    /// Milliseconds to submit it to the graphics driver.
    submit: Vec<f32>,
}

impl Pace {
    fn frame(&mut self, build: Duration, submit: Duration, audio: &djc_audio::OutputInfo) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.frames.push((now - last).as_secs_f32() * 1000.0);
            self.build.push(build.as_secs_f32() * 1000.0);
            self.submit.push(submit.as_secs_f32() * 1000.0);
        }
        if self.frames.iter().sum::<f32>() > 3000.0 {
            let stats = |v: &mut Vec<f32>| {
                v.sort_by(f32::total_cmp);
                format!(
                    "{:.2} ms, 99% under {:.2}, worst {:.2}",
                    v.iter().sum::<f32>() / v.len() as f32,
                    v[v.len() * 99 / 100],
                    v[v.len() - 1]
                )
            };
            log::debug!(
                "{} frames: every {}; build {}; submit {}; sound: {audio:?}",
                self.frames.len(),
                stats(&mut self.frames),
                stats(&mut self.build),
                stats(&mut self.submit)
            );
            self.frames.clear();
            self.build.clear();
            self.submit.clear();
        }
    }
}

impl Game {
    fn start_drawing(&mut self, window: Arc<Window>) -> anyhow::Result<()> {
        let s = &self.app.cx.settings;
        let size = window.inner_size();
        let renderer = Renderer::new(
            window.clone(),
            (size.width, size.height),
            s.sync(),
            if s.fastest_chip { None } else { display_chip(&window) },
            &self.app.cx.root.join("assets/art"),
            &|| {},
        )?;
        log::info!("drawing with {}", renderer.adapter);
        self.app.cx.fonts.dirty = true;
        self.window = Some((window, renderer));
        Ok(())
    }

    /// A driver that is being updated takes a few seconds to come back.
    fn draw_again(&mut self) -> anyhow::Result<()> {
        let Some((window, renderer)) = self.window.take() else { return Ok(()) };
        // A window can only have one surface.
        drop(renderer);
        for _ in 0..20 {
            match self.start_drawing(window.clone()) {
                Ok(()) => return Ok(()),
                Err(e) => log::warn!("{e:#}"),
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        self.start_drawing(window).context("The graphics card stopped working.")
    }

    fn redraw(&mut self, events: &ActiveEventLoop) {
        if self.window.as_ref().is_some_and(|w| w.1.lost())
            && let Err(e) = self.draw_again()
        {
            self.error = Some(e);
            events.exit();
        }
        let Some((window, renderer)) = &mut self.window else { return };
        // Wait for the display first, then read input and the clock, for the lowest latency.
        let frame = renderer.begin();
        if frame.is_none() || window.is_minimized() == Some(true) {
            // Nothing to wait for. Keep the game running without spinning.
            std::thread::sleep(Duration::from_millis(8));
        }
        let start = std::time::Instant::now();
        if !self.app.frame(&mut self.canvas, renderer.size()) {
            events.exit();
            return;
        }
        let built = start.elapsed();
        self.input.show(window, &self.app);
        if let Some(frame) = frame {
            window.pre_present_notify();
            let shift = self.app.shift();
            renderer.finish(frame, &self.canvas, &mut self.app.cx.fonts, shift);
        }
        self.pace.frame(built, start.elapsed() - built, &self.app.cx.audio.info());
        if std::mem::take(&mut self.app.cx.display_changed) {
            let s = &self.app.cx.settings;
            if s.fullscreen != self.fullscreen {
                self.fullscreen = s.fullscreen;
                window.set_fullscreen(s.fullscreen.then_some(Fullscreen::Borderless(None)));
            }
            renderer.set_sync(s.sync());
        }
    }
}

impl Game {
    fn window_event(&mut self, events: &ActiveEventLoop, event: WindowEvent) {
        if let Some((window, _)) = &self.window {
            shell::event(window, &event);
            self.input.event(window, &mut self.app, &event);
        }
        match event {
            WindowEvent::CloseRequested if self.app.close() => events.exit(),
            WindowEvent::Focused(on) => self.app.focus(on),
            WindowEvent::Resized(size) => {
                if let Some((_, r)) = &mut self.window
                    && size.width > 0
                    && size.height > 0
                {
                    r.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => self.redraw(events),
            _ => {}
        }
    }
}

fn display_chip(window: &Window) -> Option<(u32, u32)> {
    djc_platform::display_adapter(handle(window)?)
}

/// The whole program, from the start on.
struct Program {
    root: PathBuf,
    windowed: bool,
    /// Song to play by itself.
    demo: Option<String>,
    stage: Stage,
    error: Option<anyhow::Error>,
}

enum Stage {
    Closed,
    Loading(Loading),
    Playing(Box<Game>),
}

impl Program {
    /// Opens the window with the loading screen, and starts loading.
    fn open(&self, events: &ActiveEventLoop) -> anyhow::Result<Loading> {
        let settings = Settings::load(&self.root.join("userdata/settings.json"));
        let full = settings.fullscreen && !self.windowed;
        let attributes = Window::default_attributes()
            .with_title("DJ Clone")
            .with_window_icon(shell::icon())
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))
            .with_visible(false)
            .with_fullscreen(full.then_some(Fullscreen::Borderless(None)));
        let window = Arc::new(events.create_window(shell::named(attributes)).context("could not open a window")?);
        let handle = handle(&window).context("the window has no handle")?;
        djc_platform::set_background(handle, Some(loading::BACKGROUND));
        window.set_visible(true);
        let chip = if settings.fastest_chip { None } else { display_chip(&window) };
        Loading::start(window, handle, self.root.clone(), &settings, chip)
    }

    /// Everything is loaded.
    fn play(&self, loaded: Loading) -> anyhow::Result<Game> {
        let (window, mut cx, renderer) = loaded.finish()?;
        log::info!("drawing with {}", renderer.adapter);
        djc_jobs::setup().carry_on(&djc_jobs::Tools::find(&self.root));
        for e in &cx.library.errors {
            log::warn!("{e}");
        }
        cx.window = handle(&window).unwrap_or(0);
        if FOR_PLAYERS {
            // Not earlier: should this version not start, the old one is still there.
            djc_jobs::update::clean_up(&self.root);
            cx.look_for_updates();
        }
        let first: Box<dyn app::Screen> = match &self.demo {
            Some(id) => demo(&mut cx, id)?,
            None => Box::new(screens::Title::default()),
        };
        let mut app = App::new(cx, first);
        app.focus(window.has_focus());
        Ok(Game {
            canvas: Canvas::new(vec2(1920.0, 1200.0)),
            fullscreen: app.cx.settings.fullscreen,
            app,
            window: Some((window, renderer)),
            input: Default::default(),
            error: None,
            pace: Pace::default(),
        })
    }

    fn stop(&mut self, events: &ActiveEventLoop, e: anyhow::Error) {
        self.error = Some(e);
        events.exit();
    }
}

fn demo(cx: &mut Cx, id: &str) -> anyhow::Result<Box<dyn app::Screen>> {
    let song = cx.library.songs.iter().find(|s| s.id == id);
    let song = song.with_context(|| format!("there is no song called {id}"))?.clone();
    let want = cx.settings.difficulty;
    let near = song.file.charts.keys().min_by_key(|&&d| (d as i32 - want as i32).abs());
    let difficulty = *near.with_context(|| format!("{id} has no charts"))?;
    Ok(Box::new(screens::Play::new(cx, &song, difficulty, screens::Mode::Demo)?))
}

impl ApplicationHandler for Program {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if let Stage::Closed = self.stage {
            match self.open(events) {
                Ok(loading) => self.stage = Stage::Loading(loading),
                Err(e) => self.stop(events, e),
            }
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match &mut self.stage {
            Stage::Closed => {}
            Stage::Loading(loading) => match event {
                WindowEvent::CloseRequested => events.exit(),
                WindowEvent::RedrawRequested => loading.draw(true),
                _ => {}
            },
            Stage::Playing(game) => game.window_event(events, event),
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let Stage::Playing(game) = &self.stage
            && let Some((window, _)) = &game.window
        {
            shell::device(window, &event);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        match &mut self.stage {
            Stage::Loading(loading) if !loading.ready() => {
                loading.draw(false);
                let next = std::time::Instant::now() + Duration::from_millis(12);
                events.set_control_flow(ControlFlow::WaitUntil(next));
            }
            Stage::Loading(_) => {
                let Stage::Loading(loaded) = std::mem::replace(&mut self.stage, Stage::Closed) else { return };
                events.set_control_flow(ControlFlow::Poll);
                match self.play(loaded) {
                    Ok(game) => self.stage = Stage::Playing(Box::new(game)),
                    Err(e) => self.stop(events, e),
                }
            }
            Stage::Playing(game) => {
                if let Some((window, _)) = &game.window {
                    window.request_redraw();
                }
            }
            Stage::Closed => {}
        }
    }
}

fn main() -> anyhow::Result<()> {
    let done = run();
    if cfg!(not(debug_assertions))
        && let Err(e) = &done
    {
        log::error!("{e:#}");
        djc_platform::alert("DJ Clone", &e.chain().map(|c| c.to_string()).collect::<Vec<_>>().join("\n\n"));
        std::process::exit(1);
    }
    done
}

fn run() -> anyhow::Result<()> {
    let (mut root, mut windowed, mut capture, mut demo) = (None, false, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(args.next().context("--root needs a folder")?)),
            "--demo" => demo = Some(args.next().context("--demo needs a song folder name")?),
            "--windowed" => windowed = true,
            "--capture" => {
                let out = PathBuf::from(args.next().context("--capture needs a folder")?);
                capture = Some((out, args.by_ref().collect::<Vec<_>>()));
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            other => anyhow::bail!("unknown option {other}\n{HELP}"),
        }
    }
    let root = match root {
        Some(r) => r,
        None => find_root()?,
    };
    if let Some((out, names)) = capture {
        start_log(None);
        return capture::run(&root, &out, &names);
    }
    let log = prepare(&root).with_context(|| {
        format!(
            "The game cannot write to its folder:\n{}\n\nMove it to another place, such as your desktop.",
            root.display()
        )
    })?;
    if cfg!(not(debug_assertions)) {
        start_log(Some(log));
        show_crashes();
    } else {
        start_log(None);
    }
    log::info!("DJ Clone {VERSION}");
    if FOR_PLAYERS && !djc_jobs::update::enter(&root, VERSION)? {
        log::info!("a newer version has replaced this one");
        return Ok(());
    }
    let events = shell::event_loop()?;
    if cfg!(windows) {
        // Only one window of a program gets the raw movement of the mouse, and `djc_input` has one for it.
        events.listen_device_events(DeviceEvents::Never);
    }
    djc_platform::boost_frame_thread();
    let mut program = Program { root, windowed, demo, stage: Stage::Closed, error: None };
    events.run_app(&mut program)?;
    let mut error = program.error;
    if let Stage::Playing(game) = program.stage {
        game.app.cx.save_settings();
        error = error.or(game.error);
    }
    error.map_or(Ok(()), Err)
}
