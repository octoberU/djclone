use super::{Credits, DeckTest, EditList, List, SettingsScreen, SongSelect, UpdateScreen, update};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_jobs::update::{Release, possible};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Rect, vec2};

const ITEMS: [&str; 6] = ["PLAY", "EDIT", "TEST TURNTABLE", "SETTINGS", "CREDITS", "QUIT"];
/// Short versions for the posters.
const POSTERS: [&str; 6] = ["PLAY", "EDIT", "TURNTABLE", "SETTINGS", "CREDITS", "QUIT"];
const TOP: f32 = 330.0;
const PITCH: f32 = 104.0;
/// Row of a new version, if there is one, above QUIT.
const UPDATE: usize = 5;

pub struct MainMenu {
    list: List,
    t: Timeline,
    clicked: bool,
    /// A new version of the game.
    offer: Option<Release>,
}

impl MainMenu {
    pub fn new() -> Self {
        Self { list: List::new(ITEMS.len()), t: Timeline::default(), clicked: false, offer: None }
    }

    /// Adds the row for a new version. What is selected stays selected.
    pub fn offer(&mut self, release: Release) {
        self.offer = Some(release);
        self.list.len = ITEMS.len() + 1;
        if self.list.index >= UPDATE {
            self.list.index += 1;
        }
    }

    /// The item of a row, which has nothing for the new version.
    fn item(&self, row: usize) -> Option<usize> {
        match &self.offer {
            Some(_) if row == UPDATE => None,
            Some(_) if row > UPDATE => Some(row - 1),
            _ => Some(row),
        }
    }

    fn update_game(&self, cx: &mut Cx) -> Go {
        let Some(release) = &self.offer else { return Go::Stay };
        if possible(&cx.root, release) {
            return Go::Push(Box::new(UpdateScreen::new(cx, release)));
        }
        update::open_page();
        Go::Stay
    }
}

impl Screen for MainMenu {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start => {
                cx.play_sfx(|s| &s.confirm);
                let Some(item) = self.item(self.list.index) else { return self.update_game(cx) };
                match item {
                    0 => Go::Push(Box::new(SongSelect::new(cx))),
                    1 => Go::Push(Box::new(EditList::new(cx))),
                    2 => Go::Push(Box::new(DeckTest::new(cx.settings.input.flipped))),
                    3 => Go::Push(Box::new(SettingsScreen::new())),
                    4 => Go::Push(Box::new(Credits::new())),
                    _ => Go::Quit,
                }
            }
            Nav::Back => super::pop(cx),
            _ => Go::Stay,
        }
    }

    fn resume(&mut self, cx: &mut Cx) {
        // Turned off in the settings.
        if !cx.settings.updates && self.offer.take().is_some() {
            self.list.len = ITEMS.len();
            self.list.index -= (self.list.index > UPDATE) as usize;
        }
        self.t.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        if self.offer.is_none()
            && let Some(release) = cx.update().cloned()
        {
            self.offer(release);
        }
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
            // One more row takes the same room.
            let pitch = PITCH * ITEMS.len() as f32 / self.list.len as f32;
            let view = Rect::new(board.x + 24.0, TOP, board.w - 48.0, PITCH * ITEMS.len() as f32);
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
                    let (text, color) = match (self.item(i), &self.offer) {
                        (None, Some(new)) => (&*format!("UPDATE {}", new.name()), look::ACID),
                        (item, _) => (ITEMS[item.unwrap_or(0)], look::PAPER.scale(0.72)),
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
        // There are six pictures. A new version shares the first one.
        let picture = |row| self.item(row).unwrap_or(0);
        let name = |row| self.item(row).map_or("UPDATE", |i| POSTERS[i]);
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
