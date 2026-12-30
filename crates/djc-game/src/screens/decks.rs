//! The power decks of a campaign: which ones are unlocked, and which one the player uses.

use super::{List, pop};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::Power;
use djc_song::{Campaign, PowerDeck};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};

const PITCH: f32 = 104.0;

pub fn power_name(power: Power) -> &'static str {
    match power {
        Power::TapMaster => "TAP MASTER",
        Power::ScratchMaster => "SCRATCH MASTER",
        Power::Rewind => "REWIND",
        Power::Euphoria => "EUPHORIA",
        Power::Multiplier => "MULTIPLIER",
        Power::Hyperdeck => "HYPERDECK",
    }
}

pub fn power_text(power: Power) -> &'static str {
    match power {
        Power::TapMaster => "Perfect taps earn more.",
        Power::ScratchMaster => "Scratches earn more.",
        Power::Rewind => "Rewinds go back twice as far.",
        Power::Euphoria => "Euphoria lasts twice as long.",
        Power::Multiplier => "The multiplier goes up to x5.",
        Power::Hyperdeck => "A faster highway, and 25% more points.",
    }
}

pub fn power_color(power: Power) -> Color {
    match power {
        Power::TapMaster => theme::GREEN,
        Power::ScratchMaster => theme::BLUE,
        Power::Rewind => rgb(0xff6a18),
        Power::Euphoria => rgb(0x42c8f4),
        Power::Multiplier => rgb(0xe8a010),
        Power::Hyperdeck => look::PINK,
    }
}

/// The power decks that have been unlocked.
pub fn powers(cx: &Cx) -> Vec<Power> {
    let has = |power: &Power| {
        let mut all = cx.library.campaigns.iter().flat_map(|c| c.decks.iter().map(move |d| (c, d)));
        all.any(|(c, d)| d.power == *power && cx.progress.finished(c, &d.set))
    };
    Power::ALL.into_iter().filter(has).collect()
}

/// The power deck that the player uses.
pub fn power(cx: &Cx) -> Option<Power> {
    cx.settings.deck.filter(|d| powers(cx).contains(d))
}

/// What has to be done for a deck.
fn how(campaign: &Campaign, deck: &PowerDeck) -> String {
    let Some((club, set, _)) = campaign.sets().find(|s| s.1.id == deck.set) else { return String::new() };
    match &set.opponent {
        Some(rival) => format!("Beat {rival} in {}", club.name),
        None => format!("Finish {}", set.name),
    }
}

pub struct PowerDecks {
    campaign: Campaign,
    list: List,
    t: Timeline,
    /// Since the player put on a deck, or took it off.
    put: Timeline,
    clicked: bool,
}

impl PowerDecks {
    pub fn new(campaign: Campaign) -> Self {
        let list = List::new(campaign.decks.len());
        Self { list, campaign, t: Timeline::default(), put: Timeline { t: 9.0 }, clicked: false }
    }

    /// For captures: with another row.
    pub fn at(mut self, row: usize) -> Self {
        self.list.jump(row);
        self
    }

    fn has(&self, cx: &Cx, deck: &PowerDeck) -> bool {
        cx.progress.finished(&self.campaign, &deck.set)
    }

    fn put_on(&mut self, cx: &mut Cx) {
        let Some(deck) = self.campaign.decks.get(self.list.index) else { return };
        if !self.has(cx, deck) {
            cx.play_sfx(|s| &s.miss);
            return;
        }
        let worn = cx.settings.deck == Some(deck.power);
        cx.settings.deck = (!worn).then_some(deck.power);
        cx.save_settings();
        cx.play_sfx(|s| if worn { &s.back } else { &s.confirm });
        self.put.restart();
    }

    fn draw_decks(&mut self, cx: &mut Cx, c: &mut Canvas, view: Rect) {
        self.clicked |= self.list.mouse(cx, view, view.y, PITCH);
        let this = &*self;
        let row = Rect::new(view.x + 6.0, 0.0, view.w - 24.0, PITCH);
        c.scope(|c| {
            c.translate(0.0, view.y);
            look::rows(
                c,
                cx,
                &this.list,
                row,
                this.campaign.decks.len(),
                |_| true,
                |c, cx, i, r, near| {
                    let k = this.t.stagger(i, 0.14, 0.04, 0.35, Ease::OutQuint);
                    c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                    this.draw_deck(cx, c, &this.campaign.decks[i], r, near);
                },
            );
        });
    }

    fn draw_deck(&self, cx: &mut Cx, c: &mut Canvas, deck: &PowerDeck, r: Rect, near: f32) {
        let has = self.has(cx, deck);
        let left = r.x + 24.0;
        let color = look::PAPER.scale(if has { 0.9 } else { 0.5 }).mix(Color::WHITE, near);
        theme::label(c, &mut cx.fonts, power_name(deck.power), vec2(left, r.y + 48.0), 37.0, Align::Left, color);
        let color = rgb(0x9a8f90).scale(if has { 1.0 } else { 0.65 }).mix(rgb(0xffd2f0), near);
        c.text(&mut cx.fonts, Face::Regular, power_text(deck.power), vec2(left, r.y + 78.0), 24.0, Align::Left, color);
        let (right, y) = (r.right() - 24.0, r.center().y);
        if !has {
            super::campaign::lock(c, vec2(right - 12.0, y), 30.0, rgb(0xa79c8c).mix(Color::WHITE, near));
        } else if cx.settings.deck == Some(deck.power) {
            let w = cx.fonts.width(Face::Bold, "IN USE", 24.0) + 24.0 * 0.8;
            theme::tag(c, &mut cx.fonts, "IN USE", vec2(right - w, y - 15.0), 24.0);
        }
    }

    fn draw_details(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let r = Rect::new(1000.0, 236.0, 800.0, 780.0);
        let (color, _) = look::accent(Spot::Songs);
        look::slab(c, r, color, 31.0);
        let Some(deck) = self.campaign.decks.get(self.list.index) else { return };
        let has = self.has(cx, deck);
        let k = Ease::OutQuint.at(self.list.since / 0.35);
        let picture = vec2(r.center().x, r.y + 236.0);
        c.scope(|c| {
            c.fade(k);
            let pop = 1.0 + 0.10 * self.put.pulse(0.0, 0.35) - 0.06 * (1.0 - k);
            c.scale_at(picture, pop, pop);
            draw_turntable(cx, c, picture, power_color(deck.power), has);
            if !has {
                super::campaign::lock(c, picture, 110.0, rgb(0x8d8288));
            }
        });
        let m = r.center().x;
        let name = vec2(m, r.y + 552.0);
        look::letters(c, &mut cx.fonts, power_name(deck.power), name, 72.0, Align::Center, Color::WHITE);
        let text = vec2(m, r.y + 602.0);
        c.text(&mut cx.fonts, Face::Regular, power_text(deck.power), text, 31.0, Align::Center, look::CREAM);
        if !has {
            let how = how(&self.campaign, deck);
            let (how, size) = theme::shrink(&mut cx.fonts, Face::Bold, &how, 36.0, 26.0, r.w - 80.0);
            theme::label(c, &mut cx.fonts, &how, vec2(m, r.y + 676.0), size, Align::Center, look::ACID);
        } else if cx.settings.deck == Some(deck.power) {
            look::stamp(c, &mut cx.fonts, "IN USE", vec2(m, r.y + 692.0), 50.0, 17.0);
        }
    }
}

/// A turntable from above. A locked one is only a shadow.
fn draw_turntable(cx: &mut Cx, c: &mut Canvas, m: Vec2, label: Color, has: bool) {
    let r = Rect::centered(m, 500.0, 380.0);
    c.rect(r.shift(14.0, 22.0), 14.0, Paint::from(rgba(0, 0.6)).soft(30.0));
    c.rect(r, 14.0, Paint::vertical(rgb(0x34323a), rgb(0x17161a)).stroke(2.5, rgb(0x55505a)));
    if has {
        c.rect(r.grow(-10.0), 8.0, Paint::none().stroke(3.0, label.fade(0.8)).glow(14.0, label.fade(0.35)));
    }
    let at = m + vec2(-56.0, 0.0);
    c.circle(at, 172.0, rgb(0x0b0b0d));
    let turn = if has { cx.clock * 3.49 } else { 0.0 };
    theme::record(c, at, 164.0, turn, 1.0, if has { label } else { rgb(0x3a363c) });
    // The arm, with its weight and head.
    let (pivot, bend, head) = (m + vec2(190.0, -126.0), m + vec2(186.0, 50.0), m + vec2(74.0, 106.0));
    let metal = rgb(0xb9b6bd).scale(if has { 1.0 } else { 0.4 });
    c.circle(pivot, 34.0, Paint::vertical(rgb(0x48464e), rgb(0x232227)).stroke(2.0, rgb(0x5f5b66)));
    c.line(pivot + vec2(2.0, -34.0), bend, 9.0, metal);
    c.line(bend, head, 9.0, metal);
    c.circle(bend, 4.5, metal);
    c.circle(pivot, 13.0, metal);
    c.scope(|c| {
        c.rotate_at(head, 2.68);
        c.rect(Rect::centered(head, 40.0, 20.0), 3.0, rgb(0x0f0f11));
    });
    // The pitch slider.
    let track = Rect::centered(m + vec2(218.0, 122.0), 6.0, 90.0);
    c.rect(track, 3.0, rgb(0x050506));
    c.rect(Rect::centered(track.center() + vec2(0.0, -12.0), 26.0, 14.0), 2.0, metal);
    if !has {
        c.rect(r, 14.0, rgba(0x0b080c, 0.55));
    }
}

impl Screen for PowerDecks {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        self.list.nav(cx, nav);
        match nav {
            Nav::Confirm | Nav::Start => self.put_on(cx),
            Nav::Back => return pop(cx),
            _ => {}
        }
        Go::Stay
    }

    fn update(&mut self, _cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.put.tick(dt);
        self.list.tick(dt);
        Go::Stay
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let (x, w) = (124.0, 800.0);
        look::board(cx, c, Spot::Songs, (x, w), "POWER DECKS", 0.15, &t, |cx, c| {
            let decks = &self.campaign.decks;
            let has = decks.iter().filter(|d| self.has(cx, d)).count();
            let (a, b) = (has.to_string(), format!(" / {}", decks.len()));
            let right = x + w - 34.0;
            let wb = c.text(&mut cx.fonts, Face::Bold, &b, vec2(right, 256.0), 27.0, Align::Right, look::DUST);
            c.text(&mut cx.fonts, Face::Bold, &a, vec2(right - wb, 256.0), 38.0, Align::Right, look::ACID);
            self.draw_decks(cx, c, Rect::new(x + 10.0, 316.0, w - 20.0, PITCH * decks.len() as f32));
        });
        if std::mem::take(&mut self.clicked) {
            self.put_on(cx);
        }
        let how = Hang::new(-0.16, t.ease(0.08, 0.6, Ease::OutQuint));
        look::hang(cx, c, vec2(1410.0, 600.0), how, |cx, c| self.draw_details(cx, c));
        let mut hints = vec![];
        if let Some(deck) = self.campaign.decks.get(self.list.index).filter(|d| self.has(cx, d)) {
            let worn = cx.settings.deck == Some(deck.power);
            hints.push((if worn { "TAKE OFF" } else { "USE" }, theme::GREEN, "Enter"));
        }
        hints.push(("BACK", theme::RED, "Esc"));
        look::hints(cx, c, &hints);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_core::Difficulty;
    use djc_song::{Club, Set, SetKind};

    #[test]
    fn only_what_is_unlocked_can_be_used() {
        let root = std::env::temp_dir().join(format!("djclone-decks-{}", std::process::id()));
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let set = |id: &str, opponent: Option<&str>| Set {
            id: id.into(),
            name: id.to_uppercase(),
            needs: 0,
            kind: if opponent.is_some() { SetKind::DjBattle } else { SetKind::Mixes },
            mixes: vec!["mix".into()],
            opponent: opponent.map(Into::into),
        };
        let sets = vec![set("clash", Some("BO")), set("warm up", None)];
        let deck = |power, set: &str| PowerDeck { power, set: set.into() };
        let decks = vec![deck(Power::Hyperdeck, "clash"), deck(Power::Rewind, "warm up")];
        let c = Campaign { game: 2, clubs: vec![Club { name: "ROME".into(), needs: 0, sets }], decks };
        assert_eq!([0, 1].map(|i| how(&c, &c.decks[i])), ["Beat BO in ROME", "Finish WARM UP"]);

        cx.library.campaigns = vec![c.clone()];
        let mut s = PowerDecks::new(c.clone());
        s.nav(&mut cx, Nav::Confirm);
        assert_eq!((cx.settings.deck, powers(&cx)), (None, vec![]));
        cx.progress.add(&c, "clash", "mix", Difficulty::Easy, 4).unwrap();
        s.nav(&mut cx, Nav::Confirm);
        assert_eq!((cx.settings.deck, power(&cx)), (Some(Power::Hyperdeck), Some(Power::Hyperdeck)));
        s.nav(&mut cx, Nav::Down);
        s.nav(&mut cx, Nav::Confirm);
        assert_eq!(cx.settings.deck, Some(Power::Hyperdeck), "the other one is still locked");
        s.nav(&mut cx, Nav::Up);
        s.nav(&mut cx, Nav::Confirm);
        assert_eq!(cx.settings.deck, None, "taken off again");
        cx.settings.deck = Some(Power::Rewind);
        assert_eq!(power(&cx), None, "settings from elsewhere do not count");
        _ = std::fs::remove_dir_all(root);
    }
}
