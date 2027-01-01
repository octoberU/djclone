use super::{DeckTest, EditList, KeysNews, List, SettingsScreen, SongSelect, UpdateScreen, Versus, campaigns};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_jobs::update::Release;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Rect, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Play,
    /// Only with a disc that has one.
    Campaign,
    Battle,
    Edit,
    Turntable,
    Settings,
    Credits,
    /// Only if there is a new version.
    Update,
    Quit,
}

use Item::*;

const ITEMS: [Item; 9] = [Play, Campaign, Battle, Edit, Turntable, Settings, Credits, Update, Quit];

impl Item {
    fn name(self) -> &'static str {
        match self {
            Play => "PLAY",
            Campaign => "CAMPAIGN",
            Battle => "BATTLE",
            Edit => "EDIT",
            Turntable => "TEST TURNTABLE",
            Settings => "SETTINGS",
            Credits => "CREDITS",
            Update => "UPDATE",
            Quit => "QUIT",
        }
    }
    /// The short version for its poster, and the picture on it. There are six.
    fn poster(self) -> (&'static str, usize) {
        match self {
            Play | Update => (self.name(), 0),
            Campaign => (self.name(), 4),
            Battle => (self.name(), 2),
            Edit => (self.name(), 1),
            Turntable => ("TURNTABLE", 2),
            Settings => (self.name(), 3),
            Credits => (self.name(), 4),
            Quit => (self.name(), 5),
        }
    }
}

const TOP: f32 = 330.0;
/// All rows together.
const ROWS: f32 = 624.0;
/// Height of a row, unless there are too many.
const PITCH: f32 = 104.0;

pub struct MainMenu {
    items: Vec<Item>,
    list: List,
    t: Timeline,
    clicked: bool,
    /// A new version of the game.
    offer: Option<Release>,
}

impl MainMenu {
    pub fn new() -> Self {
        let mut menu = Self { items: vec![], list: List::new(0), t: Timeline::default(), clicked: false, offer: None };
        menu.fill(false);
        menu
    }

    /// Puts the rows together. What is selected stays selected.
    fn fill(&mut self, campaign: bool) {
        let shown = |i: &Item| match i {
            Campaign => campaign,
            Update => self.offer.is_some(),
            _ => true,
        };
        let items: Vec<Item> = ITEMS.into_iter().filter(shown).collect();
        if items == self.items {
            return;
        }
        let now = self.items.get(self.list.index).and_then(|now| items.iter().position(|i| i == now));
        let index = now.unwrap_or(self.list.index.min(items.len() - 1));
        self.list.len = items.len();
        if index != self.list.index {
            self.list.jump(index);
        }
        self.items = items;
    }

    /// Adds the row for a new version.
    pub fn offer(&mut self, release: Release) {
        self.offer = Some(release);
        self.fill(self.items.contains(&Campaign));
    }

    fn update_game(&self, cx: &mut Cx) -> Go {
        let Some(release) = &self.offer else { return Go::Stay };
        Go::Push(Box::new(UpdateScreen::new(cx, release)))
    }
}

impl Screen for MainMenu {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start => {
                cx.play_sfx(|s| &s.confirm);
                match self.items[self.list.index] {
                    Play => Go::Push(Box::new(SongSelect::new(cx))),
                    Campaign => Go::Push(campaigns(cx)),
                    Battle => Go::Push(Box::new(Versus::new(cx))),
                    Edit => Go::Push(Box::new(EditList::new(cx))),
                    Turntable => Go::Push(Box::new(DeckTest::new(cx.settings.input.flipped))),
                    Settings => Go::Push(Box::new(SettingsScreen::new())),
                    Credits => Go::Push(Box::new(super::Credits::new())),
                    Update => self.update_game(cx),
                    Quit => Go::Quit,
                }
            }
            Nav::Back => super::pop(cx),
            _ => Go::Stay,
        }
    }

    fn resume(&mut self, cx: &mut Cx) {
        // Turned off in the settings.
        if !cx.settings.updates {
            self.offer = None;
        }
        self.t.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        if cx.settings.keys_known < crate::settings::Settings::KEYS {
            return Go::Push(Box::<KeysNews>::default());
        }
        if self.offer.is_none()
            && let Some(release) = cx.update().cloned()
        {
            self.offer(release);
        }
        // Discs are looked for whenever songs are.
        self.fill(!cx.library.campaigns.is_empty());
        self.list.tick(dt);
        if self.list.since == 0.0 {
            cx.play_sfx(|s| &s.page);
        }
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        look::street(cx, c, Spot::Menu);
        self.draw_poster(cx, c);
        let board = Rect::new(150.0, 250.0, 760.0, 740.0);
        look::hang(cx, c, board.center(), Hang::new(0.16, t.ease(0.0, 0.55, Ease::OutQuint)), |cx, c| {
            look::slab(c, board, look::PINK, 2.0);
            // However many rows there are, they take the same room.
            let pitch = PITCH.min(ROWS / self.list.len as f32);
            let view = Rect::new(board.x + 24.0, TOP, board.w - 48.0, ROWS);
            self.clicked |= self.list.mouse(cx, view, TOP, pitch);
            let row = Rect { h: pitch, ..view };
            look::rows(
                c,
                cx,
                &self.list,
                row,
                self.list.len,
                |_| true,
                |c, cx, i, r, near| {
                    let k = t.stagger(i, 0.14, 0.045, 0.35, Ease::OutQuint);
                    c.fade(k).translate(-70.0 * (1.0 - k), 0.0);
                    let size = (66.0 + 8.0 * near) * (pitch / PITCH).sqrt();
                    let (text, color) = match (self.items[i], &self.offer) {
                        (Update, Some(new)) => (&*format!("UPDATE {}", new.name()), look::ACID),
                        (item, _) => (item.name(), look::PAPER.scale(0.72)),
                    };
                    look::letters(
                        c,
                        &mut cx.fonts,
                        text,
                        vec2(r.x + 34.0, r.center().y + size * 0.37),
                        size,
                        Align::Left,
                        color.mix(Color::WHITE, near),
                    );
                },
            );
            let k = t.ease(0.2, 0.4, Ease::OutBack);
            let logo = vec2(board.x + 250.0, board.y - 42.0);
            look::raised(c, logo, 60.0, |c| {
                c.scale_at(logo, k, k).rotate_at(logo, -0.05);
                look::logo(c, logo, 500.0, 30.0);
            });
        });
        look::hints(cx, c, &[("SELECT", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
    }
}

impl MainMenu {
    /// The poster of the highlighted row falls on top of the previous one.
    fn draw_poster(&self, cx: &mut Cx, c: &mut Canvas) {
        const LANDS: f32 = 0.17;
        let r = Rect::centered(vec2(1390.0, 560.0), 560.0, 784.0);
        let lean = |i: usize| [-0.035, 0.030, -0.020, 0.042, -0.045, 0.022][i % 6];
        let enter = self.t.ease(0.10, 0.6, Ease::OutQuint);
        let poster = |row: usize| self.items.get(row).map_or(("", 0), |i| i.poster());
        let (picture, name) = (|row| poster(row).1, |row| poster(row).0);
        let (now, last, since) = (self.list.index, self.list.left(), self.list.since);
        let fall = Ease::InQuad.at(since / LANDS);
        let hit = if since > LANDS { (-(since - LANDS) * 16.0).exp() } else { 0.0 };
        look::hang(
            cx,
            c,
            r.center(),
            Hang { pitch: 0.03 * hit, near: -40.0 * hit, ..Hang::new(-0.20, enter) },
            |cx, c| {
                // Edges of two older posters underneath.
                for (k, i) in [((now + 2) % 6, 1.9), ((now + 4) % 6, -1.5)] {
                    c.scope(|c| {
                        c.rotate_at(r.center(), lean(k) * 1.4 * i);
                        look::poster(cx, c, k, "", r.shift(14.0 * i, 6.0), 0.42);
                    });
                }
                if fall < 1.0 {
                    c.scope(|c| {
                        c.rotate_at(r.center(), lean(last));
                        look::poster(cx, c, picture(last), name(last), r, 1.0);
                    });
                }
                let k = 1.0 - fall;
                look::raised(c, r.center(), 620.0 * k, |c| {
                    c.fade((since / 0.07).min(1.0))
                        .translate(150.0 * k, -60.0 * k)
                        .rotate_at(r.center(), lean(now) + 0.30 * k);
                    look::poster(cx, c, picture(now), name(now), r, 1.0);
                });
                look::splash(c, r.center(), vec2(r.w, r.h), since - LANDS, now as u32 * 7 + 3);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_come_and_go_without_losing_the_place() {
        let mut m = MainMenu::new();
        assert_eq!(m.items, [Play, Battle, Edit, Turntable, Settings, Credits, Quit]);
        m.list.index = 3;
        m.fill(true);
        assert_eq!((m.items[1], m.list.index, m.items[m.list.index]), (Campaign, 4, Turntable));
        m.offer(Release::pretend([1, 0, 0], ""));
        assert_eq!((m.items[7], m.list.len, m.items[m.list.index]), (Update, 9, Turntable));
        // The disc is gone while its row is selected.
        m.list.index = 1;
        m.fill(false);
        assert_eq!((m.items[m.list.index], m.list.len), (Battle, 8));
    }
}
