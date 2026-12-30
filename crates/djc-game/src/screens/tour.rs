//! The way to the sets of a campaign: the game, the difficulty, and in the second game the venue.

use super::campaign::{CampaignScreen, draw_closed, draw_earned, lock, total};
use super::{List, pop};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::Difficulty;
use djc_song::{Campaign, Set};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Rect, rgb, rgba, vec2};

/// The screen for all campaigns, or for the only one.
pub fn campaigns(cx: &mut Cx) -> Box<dyn Screen> {
    match &cx.library.campaigns[..] {
        [only] => Box::new(Levels::new(only.clone(), cx)),
        all => Box::new(Games { list: List::new(all.len()), t: Timeline::default(), clicked: false }),
    }
}

/// Stars earned in some sets on a difficulty or a harder one, how many there are, and whether all of it is finished.
fn tally<'a>(
    cx: &Cx,
    campaign: &Campaign,
    sets: impl Iterator<Item = &'a Set>,
    difficulty: Difficulty,
) -> (u32, u32, bool) {
    let (mut stars, mut most, mut done) = (0, 0, true);
    for set in sets {
        for mix in &set.mixes {
            let earned = cx.progress.stars(campaign, &set.id, mix, difficulty);
            stars += earned.unwrap_or(0);
            most += 5;
            done &= earned.is_some();
        }
    }
    (stars, most, done)
}

/// The picture for a game.
fn picture(campaign: &Campaign) -> usize {
    // A crown for the second one.
    if campaign.game == 2 { 0 } else { 3 }
}

/// Chooses between the games, if both discs are there.
struct Games {
    list: List,
    t: Timeline,
    clicked: bool,
}

impl Screen for Games {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        // They hang side by side.
        let nav = match nav {
            Nav::Left => Nav::Up,
            Nav::Right => Nav::Down,
            nav => nav,
        };
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start => {
                let Some(campaign) = cx.library.campaigns.get(self.list.index).cloned() else { return Go::Stay };
                cx.play_sfx(|s| &s.confirm);
                Go::Push(Box::new(Levels::new(campaign, cx)))
            }
            Nav::Back => pop(cx),
            _ => Go::Stay,
        }
    }

    fn resume(&mut self, _cx: &mut Cx) {
        self.t.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::street(cx, c, Spot::Credits);
        let all: Vec<_> = cx.library.campaigns.iter().map(|p| (p.name().to_uppercase(), picture(p))).collect();
        for (i, (name, picture)) in all.into_iter().enumerate() {
            let near = self.list.near(i);
            let r = Rect::centered(vec2(610.0 + 700.0 * i as f32, 580.0), 520.0, 728.0);
            let enter = self.t.ease(0.1 * i as f32, 0.6, Ease::OutQuint);
            let yaw = if i == 0 { 0.14 } else { -0.14 };
            look::hang(cx, c, r.center(), Hang { near: 130.0 * near, ..Hang::new(yaw, enter) }, |cx, c| {
                let touch = cx.desk.touch(Id::new(("campaign", i)), r);
                if touch.hover {
                    cx.desk.cursor = Cursor::Hand;
                    if cx.desk.still == 0.0 && self.list.index != i {
                        self.list.index = i;
                        cx.play_sfx(|s| &s.tick);
                    }
                }
                self.clicked |= touch.clicked;
                c.rotate_at(r.center(), [-0.025, 0.030][i % 2]);
                look::poster(cx, c, picture, &name, r, 0.96 + 0.04 * near);
                if near < 1.0 {
                    c.rect(r, 0.0, rgba(0, 0.45 * (1.0 - near)));
                }
            });
        }
        look::hints(cx, c, &[("SELECT", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
    }
}

/// A row with a number of stars at its end.
struct Row {
    name: String,
    /// Of the mark in front of it.
    color: Option<Color>,
    stars: u32,
    most: u32,
    done: bool,
    /// Stars that open it, while it is closed.
    needs: Option<u32>,
}

/// Returns whether a row was clicked.
fn draw_rows(cx: &mut Cx, c: &mut Canvas, list: &mut List, t: Timeline, first: Rect, all: &[Row]) -> bool {
    let view = Rect { h: first.h * all.len() as f32, ..first };
    let clicked = list.mouse(cx, view, view.y, first.h);
    let row = Rect::new(first.x + 6.0, first.y, first.w - 12.0, first.h);
    look::rows(
        c,
        cx,
        list,
        row,
        all.len(),
        |_| true,
        |c, cx, i, r, near| {
            let k = t.stagger(i, 0.14, 0.05, 0.35, Ease::OutQuint);
            c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
            let this = &all[i];
            let y = r.center().y;
            let mut left = r.x + 26.0;
            if let Some(color) = this.color {
                c.rect(Rect::centered(vec2(left + 6.0, y), 12.0, r.h * 0.46), 2.0, color);
                left += 36.0;
            }
            let color = look::PAPER.scale(if this.needs.is_some() { 0.45 } else { 0.85 }).mix(Color::WHITE, near);
            let (name, size) =
                theme::shrink(&mut cx.fonts, Face::Poster, &this.name, 56.0, 34.0, r.right() - 250.0 - left);
            look::letters(c, &mut cx.fonts, &name, vec2(left, y + size * 0.36), size, Align::Left, color);
            let right = vec2(r.right() - 26.0, y);
            match this.needs {
                Some(needs) => draw_closed(cx, c, right, needs, near),
                None => draw_earned(cx, c, right, (this.stars, this.most), this.done, near),
            }
        },
    );
    clicked
}

/// A poster on the right that changes with the selected row.
fn draw_poster(cx: &mut Cx, c: &mut Canvas, t: Timeline, (i, name): (usize, &str), since: f32, closed: Option<u32>) {
    let r = Rect::centered(vec2(1410.0, 565.0), 500.0, 700.0);
    let enter = t.ease(0.08, 0.6, Ease::OutQuint);
    let k = Ease::OutQuint.at(since / 0.35);
    look::hang(cx, c, r.center(), Hang { near: -120.0 * (1.0 - k), ..Hang::new(-0.16, enter) }, |cx, c| {
        c.rotate_at(r.center(), 0.028);
        look::poster(cx, c, i, name, r, 1.0);
        let Some(more) = closed else { return };
        look::raised(c, r.center(), 170.0, |c| {
            c.rect(r.grow(14.0), 0.0, rgba(0x0b080c, 0.80));
            let m = r.center();
            lock(c, m + vec2(0.0, -60.0), 120.0, rgb(0x8d8288));
            let text = format!("{more} more stars");
            theme::label(c, &mut cx.fonts, &text, m + vec2(0.0, 80.0), 44.0, Align::Center, look::PAPER);
        });
    });
}

/// Chooses the difficulty of a campaign. Each one has stars of its own, and those of harder ones count too.
pub struct Levels {
    campaign: Campaign,
    list: List,
    t: Timeline,
    clicked: bool,
}

impl Levels {
    pub fn new(campaign: Campaign, cx: &Cx) -> Self {
        let mut list = List::new(Difficulty::ALL.len());
        list.jump(cx.settings.difficulty as usize);
        Self { campaign, list, t: Timeline::default(), clicked: false }
    }
}

impl Screen for Levels {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start => {
                cx.play_sfx(|s| &s.confirm);
                cx.settings.difficulty = Difficulty::ALL[self.list.index];
                cx.save_settings();
                let campaign = self.campaign.clone();
                Go::Push(if campaign.clubs.len() > 1 {
                    Box::new(Venues::new(campaign, cx))
                } else {
                    Box::new(CampaignScreen::new(campaign, 0, cx))
                })
            }
            Nav::Back => pop(cx),
            _ => Go::Stay,
        }
    }

    fn resume(&mut self, _cx: &mut Cx) {
        self.t.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        cx.street.label = theme::difficulty(Difficulty::ALL[self.list.index]);
        let rows = Difficulty::ALL.map(|d| {
            let (stars, most, done) = tally(cx, &self.campaign, self.campaign.sets().map(|s| s.1), d);
            let color = Some(theme::difficulty(d));
            Row { name: d.name().to_uppercase(), color, stars, most, done, needs: None }
        });
        look::board(cx, c, Spot::Credits, (124.0, 800.0), "DIFFICULTY", 0.15, &t, |cx, c| {
            self.clicked |= draw_rows(cx, c, &mut self.list, t, Rect::new(134.0, 340.0, 780.0, 152.0), &rows);
        });
        let name = self.campaign.name().to_uppercase();
        draw_poster(cx, c, t, (picture(&self.campaign), &name), 9.0, None);
        look::hints(cx, c, &[("SELECT", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")]);
    }
}

/// Chooses a venue of the second game.
pub struct Venues {
    campaign: Campaign,
    list: List,
    stars: u32,
    t: Timeline,
    clicked: bool,
}

impl Venues {
    pub fn new(campaign: Campaign, cx: &Cx) -> Self {
        let mut list = List::new(campaign.clubs.len());
        let stars = cx.progress.total(&campaign, cx.settings.difficulty);
        // Where the player left off: the first open set with something left to do.
        let left = |s: &Set| !tally(cx, &campaign, [s].into_iter(), cx.settings.difficulty).2;
        let next = |c: &djc_song::Club| c.sets.iter().any(|s| stars >= c.needs.max(s.needs) && left(s));
        list.jump(campaign.clubs.iter().position(next).unwrap_or(0));
        Self { campaign, list, stars, t: Timeline::default(), clicked: false }
    }

    /// Stars that are missing for a venue.
    fn missing(&self, venue: usize) -> Option<u32> {
        self.campaign.clubs[venue].needs.checked_sub(self.stars).filter(|&n| n > 0)
    }
}

impl Screen for Venues {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start if self.missing(self.list.index).is_some() => {
                cx.play_sfx(|s| &s.miss);
                Go::Stay
            }
            Nav::Confirm | Nav::Start => {
                cx.play_sfx(|s| &s.confirm);
                Go::Push(Box::new(CampaignScreen::new(self.campaign.clone(), self.list.index, cx)))
            }
            Nav::Back => pop(cx),
            _ => Go::Stay,
        }
    }

    fn resume(&mut self, cx: &mut Cx) {
        self.t.restart();
        self.stars = cx.progress.total(&self.campaign, cx.settings.difficulty);
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let (t, d) = (self.t, cx.settings.difficulty);
        cx.street.label = theme::difficulty(d);
        let row = |(i, club): (usize, &djc_song::Club)| {
            let (stars, most, done) = tally(cx, &self.campaign, club.sets.iter(), d);
            let needs = self.missing(i).map(|_| club.needs);
            Row { name: club.name.clone(), color: None, stars, most, done, needs }
        };
        let rows: Vec<Row> = self.campaign.clubs.iter().enumerate().map(row).collect();
        let most = rows.iter().map(|r| r.most).sum();
        let (x, w) = (124.0, 800.0);
        look::board(cx, c, Spot::Scores, (x, w), "VENUE", 0.15, &t, |cx, c| {
            self.clicked |= draw_rows(cx, c, &mut self.list, t, Rect::new(x + 10.0, 318.0, w - 20.0, 114.0), &rows);
            total(cx, c, vec2(x + w - 150.0, 236.0), self.stars, most, d);
        });
        let i = self.list.index;
        draw_poster(cx, c, t, (PICTURES[i % 6], &rows[i].name), self.list.since, self.missing(i));
        let mut hints = vec![];
        if self.missing(i).is_none() {
            hints.push(("SELECT", theme::GREEN, "Enter"));
        }
        hints.push(("BACK", theme::RED, "Esc"));
        look::hints(cx, c, &hints);
    }
}

/// The posters of the venues.
const PICTURES: [usize; 6] = [3, 1, 2, 4, 5, 0];

#[cfg(test)]
mod tests {
    use super::*;
    use djc_song::{Club, SetKind};

    #[test]
    fn each_difficulty_has_its_own_way_through_the_venues() {
        let root = std::env::temp_dir().join(format!("djclone-tour-{}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let club = |name: &str, needs| {
            let mixes = vec!["one".into(), "two".into()];
            let set = Set { id: name.into(), name: name.into(), needs, kind: SetKind::Mixes, mixes, opponent: None };
            Club { name: name.into(), needs, sets: vec![set] }
        };
        let campaign =
            Campaign { game: 2, clubs: vec![club("ROME", 0), club("OSLO", 4), club("LIMA", 9)], decks: vec![] };
        cx.library.campaigns = vec![campaign.clone()];
        for (mix, difficulty, stars) in [("one", Difficulty::Hard, 5), ("two", Difficulty::Easy, 2)] {
            cx.progress.add(&campaign, "ROME", mix, difficulty, stars).unwrap();
        }
        // The only campaign starts with the difficulty.
        cx.settings.difficulty = Difficulty::Hard;
        let mut s = campaigns(&mut cx);
        assert!(matches!(s.nav(&mut cx, Nav::Down), Go::Stay));
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_)));
        assert_eq!(cx.settings.difficulty, Difficulty::Expert);

        let mut open = |difficulty| {
            cx.settings.difficulty = difficulty;
            let mut s = Venues::new(campaign.clone(), &cx);
            let at = s.list.index;
            let opens = [0, 1, 2].map(|i| {
                s.list.index = i;
                matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_))
            });
            (s.stars, at, opens)
        };
        assert_eq!(open(Difficulty::Easy), (7, 1, [true, true, false]), "stars of harder ones count");
        assert_eq!(open(Difficulty::Hard), (5, 0, [true, true, false]));
        assert_eq!(open(Difficulty::Expert), (0, 0, [true, false, false]), "those of easier ones do not");
        _ = std::fs::remove_dir_all(root);
    }
}
