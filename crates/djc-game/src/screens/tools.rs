//! Downloads the programs that find beats and split songs. The work itself goes on in the background.

use super::List;
use crate::app::{Cx, Go, Nav, Screen};
use crate::look;
use crate::street::Spot;
use crate::theme;
use djc_jobs::{Kit, Need, Phase, Status, Tools, need, setup};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Rect, ShapeKind, rgb, rgba, vec2};

const ABOUT: &str = "Two programs find the beats of a song and split it into drums, bass, vocals and the rest. \
                     They are downloaded once. New versions of the game keep them.";
/// Panel (x, width).
const PANEL: (f32, f32) = (310.0, 1300.0);
const X: f32 = PANEL.0 + 50.0;
const RIGHT: f32 = PANEL.0 + PANEL.1 - 50.0;
const TOP: f32 = 570.0;
const PITCH: f32 = 76.0;
const BAR: Rect = Rect { x: X, y: 850.0, w: RIGHT - X, h: 16.0 };

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Card,
    Download,
    Remove,
}

pub struct ToolsScreen {
    list: List,
    t: Timeline,
    clicked: bool,
    tools: Tools,
    kit: Kit,
    need: Need,
    beats: bool,
    stems: bool,
    removable: bool,
    status: Status,
    busy: bool,
    /// Seconds until the disk is looked at again.
    look: f32,
    /// Remove was pressed once.
    sure: bool,
}

impl ToolsScreen {
    pub fn new(cx: &Cx) -> Self {
        let tools = Tools::find(&cx.root);
        let mut screen = Self {
            list: List::new(0),
            t: Timeline::default(),
            clicked: false,
            kit: setup().kit(&tools),
            tools,
            need: Need::default(),
            beats: false,
            stems: false,
            removable: false,
            status: Status::default(),
            busy: false,
            look: 0.0,
            sure: false,
        };
        screen.refresh();
        screen
    }

    fn refresh(&mut self) {
        self.look = 0.5;
        (self.beats, self.stems) = (self.tools.finds_beats(), self.tools.splits_songs());
        self.removable = setup().removable(&self.tools);
        if !self.busy {
            self.need = need(&self.tools, self.kit);
        }
        self.list.len = self.rows().len();
        self.list.index = self.list.index.min(self.list.len.saturating_sub(1));
    }

    fn rows(&self) -> Vec<Row> {
        let missing = !self.beats || !self.stems;
        let removing = matches!(self.status.phase, Phase::Installing(_, _)) && !missing;
        let mut rows = vec![];
        if self.busy {
            if !removing {
                rows.push(Row::Download);
            }
            return rows;
        }
        if missing {
            rows.extend([Row::Card, Row::Download]);
        }
        if self.removable {
            rows.push(Row::Remove);
        }
        rows
    }

    fn choose(&mut self, cx: &mut Cx, step: usize) {
        let i = Kit::ALL.iter().position(|k| *k == self.kit).unwrap_or(0);
        self.kit = Kit::ALL[(i + step) % Kit::ALL.len()];
        self.refresh();
        cx.play_sfx(|s| &s.tick);
    }

    fn confirm(&mut self, cx: &mut Cx) {
        let Some(&row) = self.rows().get(self.list.index) else { return };
        let sure = std::mem::take(&mut self.sure);
        match row {
            Row::Card => return self.choose(cx, 1),
            Row::Download if self.busy => setup().pause(),
            Row::Download => setup().start(&self.tools, self.kit),
            Row::Remove if sure => setup().remove(&self.tools),
            Row::Remove => self.sure = true,
        }
        cx.play_sfx(|s| &s.confirm);
        self.look = 0.0;
    }

    /// The name of a row and what it is set to.
    fn describe(&self, row: Row) -> (&'static str, String) {
        match row {
            Row::Card => ("Graphics card", self.kit.name().into()),
            Row::Download if self.busy => ("Pause", String::new()),
            Row::Download if self.need.have > 0 => ("Continue", size(self.need.total - self.need.have) + " left"),
            Row::Download => ("Download", size(self.need.total)),
            Row::Remove if self.sure => ("Press again to remove", String::new()),
            Row::Remove => ("Remove the tools", String::new()),
        }
    }

    /// The line above the bar.
    fn words(&self) -> String {
        let s = &self.status;
        match &s.phase {
            Phase::Getting => {
                let left = s.total.saturating_sub(s.done);
                let time = if s.speed > 1e4 { time(left as f32 / s.speed) } else { String::new() };
                format!("{} of {}, {:.0} MB per second{time}", size(s.done), size(s.total), s.speed / 1e6)
            }
            Phase::Offline => "No connection. It goes on by itself when there is one.".into(),
            Phase::Installing(what, part) if *part > 0.0 => format!("{what}, {:.0}%", part * 100.0),
            Phase::Installing(what, _) => format!("{what}…"),
            Phase::Stopping => "Pausing…".into(),
            Phase::Failed(why) => why.clone(),
            Phase::Idle => String::new(),
        }
    }

    fn help(&self) -> String {
        if self.busy {
            return "You can use the game in the meantime. If you close it, the download goes on the next time.".into();
        }
        if self.beats && self.stems {
            return "Both tools are ready.".into();
        }
        let slow = if self.kit.fast_beats() { "" } else { " Beats are found by the processor, which takes longer." };
        let fit = if self.kit == Kit::best() { "This is the set for your computer." } else { "" };
        format!("{fit}{slow} It needs {} of free space for a while.", size(self.need.space)).trim().into()
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{} MB", bytes / 1_000_000) }
}

fn time(seconds: f32) -> String {
    match seconds as u32 {
        0..60 => ", less than a minute left".into(),
        s @ 60..5400 => format!(", about {} min left", s.div_ceil(60)),
        s => format!(", about {} h left", (s + 1800) / 3600),
    }
}

impl Screen for ToolsScreen {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.list.nav(cx, nav) {
            self.sure = false;
        }
        let card = self.rows().get(self.list.index) == Some(&Row::Card);
        match nav {
            Nav::Back => return super::pop(cx),
            Nav::Left if card => self.choose(cx, Kit::ALL.len() - 1),
            Nav::Right if card => self.choose(cx, 1),
            Nav::Confirm | Nav::Start => self.confirm(cx),
            _ => {}
        }
        Go::Stay
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        self.look -= dt;
        let busy = setup().busy();
        self.status = setup().status();
        if self.look <= 0.0 || busy != self.busy {
            self.busy = busy;
            self.refresh();
        }
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::board(cx, c, Spot::Settings, PANEL, "EDITOR TOOLS", 0.07, &t, |cx, c| self.draw_board(cx, c));
        look::hints(cx, c, &[("SELECT", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
    }
}

impl ToolsScreen {
    fn draw_board(&mut self, cx: &mut Cx, c: &mut Canvas) {
        for (i, line) in cx.fonts.wrap(Face::Regular, ABOUT, 28.0, RIGHT - X).iter().enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                line,
                vec2(X, 330.0 + 38.0 * i as f32),
                28.0,
                Align::Left,
                theme::TEXT,
            );
        }
        for (i, (name, there)) in [("Beat finder", self.beats), ("Stem splitter", self.stems)].into_iter().enumerate() {
            let y = 456.0 + 48.0 * i as f32;
            theme::label(c, &mut cx.fonts, name, vec2(X, y), 32.0, Align::Left, theme::TEXT);
            let (words, color) = if there { ("Ready", theme::GREEN) } else { ("Not installed", theme::MUTED) };
            theme::label(c, &mut cx.fonts, words, vec2(RIGHT, y), 32.0, Align::Right, color);
        }
        c.rect(Rect::new(X, 526.0, RIGHT - X, 2.0), 0.0, rgba(0xffffff, 0.10));

        let rows = self.rows();
        let view = Rect::new(X - 20.0, TOP, RIGHT - X + 40.0, PITCH * rows.len() as f32);
        let index = self.list.index;
        self.clicked |= !rows.is_empty() && self.list.mouse(cx, view, TOP, PITCH);
        if self.list.index != index {
            self.sure = false;
        }
        if !rows.is_empty() {
            let bar = Rect::new(view.x, TOP + self.list.position() * PITCH + 4.0, view.w, PITCH - 8.0);
            look::mark(c, bar, self.list.index as f32, self.list.since);
        }
        for (i, &row) in rows.iter().enumerate() {
            let near = self.list.near(i);
            let k = self.t.stagger(i, 0.05, 0.03, 0.3, Ease::OutQuint);
            let base = TOP + i as f32 * PITCH + 50.0;
            let color = rgb(0xaaaaaa).mix(Color::WHITE, near);
            let (name, value) = self.describe(row);
            c.scope(|c| {
                c.fade(k).translate(-40.0 * (1.0 - k), 0.0);
                theme::label(c, &mut cx.fonts, name, vec2(X, base), 36.0, Align::Left, color);
                let right = if row == Row::Card { RIGHT - 34.0 } else { RIGHT };
                let w = theme::label(c, &mut cx.fonts, &value, vec2(right, base), 36.0, Align::Right, color);
                if row == Row::Card {
                    for (x, turn) in [(right - w - 28.0, std::f32::consts::PI), (RIGHT - 8.0, 0.0)] {
                        let at = vec2(x, base - 12.0);
                        c.scope(|c| {
                            c.rotate_at(at, turn);
                            c.shape(ShapeKind::Triangle, Rect::centered(at, 16.0, 22.0), 1.0, [0.0; 4], color);
                        });
                    }
                }
            });
        }

        let failed = matches!(self.status.phase, Phase::Failed(_));
        let color = if failed { theme::RED } else { theme::TEXT };
        for (i, line) in cx.fonts.wrap(Face::Regular, &self.words(), 27.0, BAR.w).iter().take(2).enumerate() {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                line,
                vec2(X, BAR.y - 18.0 + 34.0 * i as f32),
                27.0,
                Align::Left,
                color,
            );
        }
        // Some steps cannot tell how far they are.
        if self.busy && !matches!(self.status.phase, Phase::Installing(_, 0.0)) {
            let part = match self.status.phase {
                Phase::Installing(_, part) => part,
                _ => self.status.done as f32 / self.status.total.max(1) as f32,
            };
            c.rect(BAR, 3.0, rgba(0, 0.55));
            c.rect(Rect { w: BAR.w * part.clamp(0.0, 1.0), ..BAR }, 3.0, look::ACID);
        }
        for (i, line) in cx.fonts.wrap(Face::Regular, &self.help(), 25.0, BAR.w).iter().take(2).enumerate() {
            let at = vec2(X, 930.0 + 32.0 * i as f32);
            c.text(&mut cx.fonts, Face::Regular, line, at, 25.0, Align::Left, rgb(0xc4c4c4));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_are_short() {
        assert_eq!((size(4_935_000_000), size(83_900_000)), ("4.9 GB".into(), "83 MB".into()));
        assert_eq!(time(12.0), ", less than a minute left");
        assert_eq!(time(61.0), ", about 2 min left");
        assert_eq!(time(7300.0), ", about 2 h left");
    }
}
