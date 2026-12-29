//! Shows what is new in a version of the game, asks whether to get it, then downloads and starts it. Only opens from
//! the main menu, so there is no song and no unsaved work.

mod notes;

use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::street::Spot;
use crate::theme;
use crate::widgets::{Look, button};
use djc_jobs::Job;
use djc_jobs::update::{OFFLINE, PAGE, Ready, Release, download, install, possible, version};
use djc_ui::anim::{Spring, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Rect, rgba, vec2};
use notes::Notes;

/// Panel (x, width).
const PANEL: (f32, f32) = (460.0, 1000.0);
const X: f32 = PANEL.0 + 60.0;
const RIGHT: f32 = PANEL.0 + PANEL.1 - 60.0;
/// The release notes, or what went wrong.
const VIEW: Rect = Rect { x: X, y: 440.0, w: RIGHT - X, h: 400.0 };
const BAR: Rect = Rect { x: X, y: 896.0, w: RIGHT - X, h: 26.0 };
/// The first of two buttons.
const BUTTON: Rect = Rect { x: RIGHT - 446.0, y: 904.0, w: 216.0, h: 62.0 };
/// One step of the arrows, the platter or the wheel.
const STEP: f32 = 76.0;

pub enum Stage {
    Asking,
    /// The player has to get it from the page, as the game cannot replace itself.
    ByHand,
    Getting(Job<Ready>),
    /// Must not be interrupted. Takes a moment.
    Installing(Job<()>),
    Failed(String),
    /// For captures.
    Posed(f32),
}

pub struct UpdateScreen {
    release: Release,
    notes: Notes,
    scroll: Spring,
    stage: Stage,
    t: Timeline,
    /// The button that was clicked.
    clicked: Option<Nav>,
}

impl UpdateScreen {
    pub fn new(cx: &mut Cx, release: &Release) -> Self {
        let stage = if possible(&cx.root, release) { Stage::Asking } else { Stage::ByHand };
        Self::at(cx, release, stage)
    }

    pub fn at(cx: &mut Cx, release: &Release, stage: Stage) -> Self {
        Self {
            // Room for the scrollbar.
            notes: Notes::new(&mut cx.fonts, &release.notes, VIEW.w - 30.0),
            release: release.clone(),
            scroll: Spring::new(0.0, 5.0, 1.0),
            stage,
            t: Timeline::default(),
            clicked: None,
        }
    }

    /// Returns whether there was anything left to scroll.
    fn scroll(&mut self, by: f32) -> bool {
        let to = (self.scroll.target + by).clamp(0.0, (self.notes.height - VIEW.h).max(0.0));
        let moved = to != self.scroll.target && !matches!(self.stage, Stage::Failed(_));
        if moved {
            self.scroll.target = to;
        }
        moved
    }

    /// What the green and the red button do, if there is a choice.
    fn answers(&self) -> Option<[&'static str; 2]> {
        match self.stage {
            Stage::Asking => Some(["UPDATE", "NOT NOW"]),
            Stage::ByHand => Some(["OPEN PAGE", "NOT NOW"]),
            Stage::Failed(_) => Some(["OPEN PAGE", "BACK"]),
            _ => None,
        }
    }
}

/// The page to download the game by hand.
fn open_page() {
    if let Err(e) = djc_platform::open_page(PAGE) {
        log::warn!("the browser could not be opened: {e}");
    }
}

impl Screen for UpdateScreen {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        match (&self.stage, nav) {
            (_, Nav::Up | Nav::Down) => {
                if self.scroll(if nav == Nav::Up { -STEP } else { STEP }) {
                    cx.play_sfx(|s| &s.tick);
                }
            }
            (Stage::Installing(_), _) => {}
            (_, Nav::Back) => return super::pop(cx),
            (Stage::Asking, Nav::Confirm | Nav::Start) => {
                cx.play_sfx(|s| &s.confirm);
                self.stage = Stage::Getting(download(&cx.root, &self.release));
            }
            (Stage::ByHand | Stage::Failed(_), Nav::Confirm | Nav::Start) => {
                cx.play_sfx(|s| &s.confirm);
                open_page();
            }
            _ => {}
        }
        Go::Stay
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.scroll.tick(dt);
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
        self.clicked.take().map_or(Go::Stay, |nav| self.nav(cx, nav))
    }

    fn close(&mut self, _cx: &mut Cx) -> bool {
        !matches!(self.stage, Stage::Installing(_))
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::board(cx, c, Spot::Settings, PANEL, "UPDATE", -0.07, &t, |cx, c| self.draw_board(cx, c));
        match (self.answers(), &self.stage) {
            (Some([yes, no]), _) => look::hints(cx, c, &[(yes, theme::GREEN, "Enter"), (no, theme::RED, "Esc")]),
            (None, Stage::Installing(_)) => {}
            (None, _) => look::hints(cx, c, &[("CANCEL", theme::RED, "Esc")]),
        }
    }
}

impl UpdateScreen {
    fn draw_board(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::letters(c, &mut cx.fonts, &self.release.name(), vec2(X, 394.0), 130.0, Align::Left, look::ACID);
        if let Some(own) = version(crate::VERSION) {
            let words = format!("Current: {}", own.map(|n| n.to_string()).join("."));
            theme::label(c, &mut cx.fonts, &words, vec2(RIGHT, 394.0), 32.0, Align::Right, theme::MUTED);
        }
        for y in [VIEW.y - 14.0, VIEW.bottom() + 14.0] {
            c.rect(Rect::new(X, y, VIEW.w, 2.0), 0.0, rgba(0xffffff, 0.10));
        }
        let line = |c: &mut Canvas, cx: &mut Cx, i: usize, text: &str, color: Color| {
            let at = vec2(X, VIEW.y + 28.0 + 38.0 * i as f32);
            c.text(&mut cx.fonts, Face::Regular, text, at, 28.0, Align::Left, color);
        };
        if let Stage::Failed(why) = &self.stage {
            for (i, text) in cx.fonts.wrap(Face::Regular, why, 28.0, VIEW.w).iter().take(10).enumerate() {
                line(c, cx, i, text, theme::TEXT);
            }
        } else if self.notes.is_empty() {
            line(c, cx, 0, "No release notes", theme::MUTED);
        } else {
            let notches = cx.desk.wheel_over(VIEW);
            self.scroll(-notches * STEP);
            self.notes.draw(c, &mut cx.fonts, VIEW, self.scroll.value);
            look::scrollbar(c, VIEW, self.notes.height, self.scroll.value);
        }
        self.draw_question(cx, c);
        self.draw_progress(cx, c);
    }

    fn draw_question(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(answers) = self.answers() else { return };
        let question = match self.stage {
            Stage::Asking => "Update now?",
            Stage::ByHand => "This copy cannot update itself",
            _ => "The update failed",
        };
        let (question, size) = theme::shrink(&mut cx.fonts, Face::Bold, question, 38.0, 24.0, BUTTON.x - X - 30.0);
        let at = vec2(X, BUTTON.center().y + 0.35 * size);
        theme::label(c, &mut cx.fonts, &question, at, size, Align::Left, theme::TEXT);
        for (i, (text, nav)) in answers.into_iter().zip([Nav::Confirm, Nav::Back]).enumerate() {
            let look = if i == 0 { Look::Main } else { Look::Plain };
            if button(c, cx, ("update", i), BUTTON.shift(230.0 * i as f32, 0.0), text, look) {
                self.clicked = Some(nav);
            }
        }
    }

    fn draw_progress(&self, cx: &mut Cx, c: &mut Canvas) {
        let (part, words) = match &self.stage {
            Stage::Getting(job) => (job.part(), job.stage()),
            Stage::Installing(_) => (1.0, ""),
            Stage::Posed(part) => (*part, ""),
            _ => return,
        };
        c.rect(BAR, 4.0, rgba(0, 0.55));
        c.rect(Rect { w: BAR.w * part, ..BAR }, 4.0, look::ACID);
        let words = if words == OFFLINE { words.to_string() } else { format!("{:.0}%", part * 100.0) };
        let at = vec2(BAR.center().x, BAR.y + 78.0);
        theme::label(c, &mut cx.fonts, &words, at, 40.0, Align::Center, theme::TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_downloaded_before_the_player_agrees() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut cx = Cx::new(&root, true).unwrap();
        // It has no zip file, so a download fails at once.
        let release = Release::pretend([9, 0, 0], &"- A line\n".repeat(40));
        let mut s = UpdateScreen::new(&mut cx, &release);
        assert!(matches!(s.stage, Stage::ByHand), "there is nothing the game could install");

        s.stage = Stage::Asking;
        for nav in [Nav::Down, Nav::Down, Nav::Up, Nav::Left, Nav::Alt] {
            assert!(matches!(s.nav(&mut cx, nav), Go::Stay));
        }
        (0..100).for_each(|_| _ = s.update(&mut cx, 0.01));
        assert!(matches!(s.stage, Stage::Asking));
        assert!((s.scroll.value - STEP).abs() < 1.0, "{}", s.scroll.value);
        (0..99).for_each(|_| _ = s.nav(&mut cx, Nav::Down));
        assert_eq!(s.scroll.target, s.notes.height - VIEW.h, "it ends with the last line");
        assert!(matches!(s.nav(&mut cx, Nav::Back), Go::Pop), "not now");

        s.nav(&mut cx, Nav::Confirm);
        assert!(matches!(s.stage, Stage::Getting(_)));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while matches!(s.stage, Stage::Getting(_)) && std::time::Instant::now() < until {
            s.update(&mut cx, 0.01);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(matches!(s.stage, Stage::Failed(_)));
    }
}
