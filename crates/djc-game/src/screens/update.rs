//! Downloads a new version of the game and starts it. Only opens from the main menu, so there is no song and no
//! unsaved work.

use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::street::Spot;
use crate::theme;
use djc_jobs::Job;
use djc_jobs::update::{OFFLINE, PAGE, Ready, Release, download, install};
use djc_ui::anim::Timeline;
use djc_ui::{Align, Canvas, Face, MouseButton, Rect, rgba, vec2};

/// Panel (x, width).
const PANEL: (f32, f32) = (460.0, 1000.0);
const X: f32 = PANEL.0 + 60.0;
const BAR: Rect = Rect { x: X, y: 690.0, w: PANEL.1 - 120.0, h: 26.0 };

enum Stage {
    Getting(Job<Ready>),
    /// Must not be interrupted. Takes a moment.
    Installing(Job<()>),
    Failed(String),
    /// For captures.
    Posed(f32),
}

pub struct UpdateScreen {
    version: String,
    stage: Stage,
    t: Timeline,
    clicked: bool,
}

impl UpdateScreen {
    pub fn new(cx: &Cx, release: &Release) -> Self {
        Self::at(release, Stage::Getting(download(&cx.root, release)))
    }

    pub fn posed(release: &Release, failed: Option<&str>) -> Self {
        Self::at(release, failed.map_or(Stage::Posed(0.62), |why| Stage::Failed(why.into())))
    }

    fn at(release: &Release, stage: Stage) -> Self {
        Self { version: release.name(), stage, t: Timeline::default(), clicked: false }
    }
}

/// The page to download the game by hand.
pub fn open_page() {
    if let Err(e) = djc_platform::open_page(PAGE) {
        log::warn!("the browser could not be opened: {e}");
    }
}

impl Screen for UpdateScreen {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match (&self.stage, nav) {
            (Stage::Installing(_), _) => Go::Stay,
            (_, Nav::Back) => super::pop(cx),
            (Stage::Failed(_), Nav::Confirm | Nav::Start) => {
                cx.play_sfx(|s| &s.confirm);
                open_page();
                Go::Stay
            }
            _ => Go::Stay,
        }
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        let done = match &self.stage {
            Stage::Getting(job) => job.poll().map(|r| {
                r.map(|ready| {
                    // The new version reads them when it starts.
                    cx.save_settings();
                    Some(Stage::Installing(install(ready, std::env::args().skip(1).collect())))
                })
            }),
            Stage::Installing(job) => job.poll().map(|r| r.map(|()| None)),
            _ => None,
        };
        match done {
            None => {}
            // The new version waits until this one has closed.
            Some(Ok(None)) => return Go::Quit,
            Some(Ok(Some(next))) => self.stage = next,
            Some(Err(e)) => {
                log::warn!("the update failed: {e:#}");
                self.stage = Stage::Failed(format!("{e:#}"));
            }
        }
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn close(&mut self, _cx: &mut Cx) -> bool {
        !matches!(self.stage, Stage::Installing(_))
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::board(cx, c, Spot::Settings, PANEL, "UPDATE", -0.07, &t, |cx, c| self.draw_board(cx, c));
        let back = ("CANCEL", theme::RED, "Esc");
        match self.stage {
            Stage::Installing(_) => {}
            Stage::Failed(_) => {
                look::hints(cx, c, &[("DOWNLOAD PAGE", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
            }
            _ => look::hints(cx, c, &[back]),
        }
    }
}

impl UpdateScreen {
    fn draw_board(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let middle = PANEL.0 + PANEL.1 / 2.0;
        look::letters(c, &mut cx.fonts, &self.version, vec2(middle, 560.0), 210.0, Align::Center, look::ACID);
        let (part, words) = match &self.stage {
            Stage::Failed(why) => {
                self.clicked |= cx.desk.pressed(MouseButton::Left, Rect::new(PANEL.0, 196.0, PANEL.1, 834.0));
                for (i, line) in cx.fonts.wrap(Face::Regular, why, 28.0, BAR.w).iter().take(8).enumerate() {
                    let at = vec2(middle, BAR.y + 38.0 * i as f32);
                    c.text(&mut cx.fonts, Face::Regular, line, at, 28.0, Align::Center, theme::TEXT);
                }
                return;
            }
            Stage::Getting(job) => (job.part(), job.stage()),
            Stage::Installing(_) => (1.0, ""),
            Stage::Posed(part) => (*part, ""),
        };
        c.rect(BAR, 4.0, rgba(0, 0.55));
        c.rect(Rect { w: BAR.w * part, ..BAR }, 4.0, look::ACID);
        let words = if words == OFFLINE { words.to_string() } else { format!("{:.0}%", part * 100.0) };
        theme::label(c, &mut cx.fonts, &words, vec2(middle, BAR.y + 90.0), 40.0, Align::Center, theme::TEXT);
    }
}
