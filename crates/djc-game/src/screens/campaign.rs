//! The sets of a campaign, or of one venue in it. They open with stars.

use super::decks::{PowerDecks, power, power_name};
use super::duel::{Control, Duel, Player, Setup, draw_power};
use super::{List, Mode as PlayMode, Play, pop};
use crate::app::{Cx, Finished, Go, Loading, Nav, Screen, load_music};
use crate::highway::effects::Dice;
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::battle::Mode;
use djc_core::{Difficulty, Power};
use djc_platform::host_time;
use djc_song::{Campaign, Set, SetKind, Song};
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Paint, Rect, Vec2, rgb, rgba, vec2};
use std::collections::VecDeque;
use std::sync::Arc;

/// Sets that fit on the left board, and mixes on the right one.
const SETS: usize = 7;
const SET_PITCH: f32 = 98.0;
const MIXES: usize = 5;
const MIX_PITCH: f32 = 86.0;
/// Seconds before a preview loads, so scrolling stays cheap.
const SETTLE: f32 = 0.2;
/// Seconds that each piece of news stays.
const NEWS: f32 = 4.0;

/// The stars of a campaign on a black stroke, and the difficulty that they are for.
pub(super) fn total(cx: &mut Cx, c: &mut Canvas, at: Vec2, stars: u32, most: u32, difficulty: Difficulty) {
    let (a, b) = (stars.to_string(), format!(" / {most}"));
    let (wa, wb) = (cx.fonts.width(Face::Poster, &a, 46.0), cx.fonts.width(Face::Bold, &b, 28.0));
    let all = 62.0 + wa + wb;
    let r = Rect::centered(at, all + 120.0, 76.0);
    look::stroke(c, r, 23.0, 1.0, look::INK.fade(0.94), look::INK.fade(0.88));
    let x = at.x - all / 2.0;
    look::sticker(c, vec2(x + 22.0, at.y), 20.0, 0.0);
    look::letters(c, &mut cx.fonts, &a, vec2(x + 58.0, at.y + 17.0), 46.0, Align::Left, look::ACID);
    c.text(&mut cx.fonts, Face::Bold, &b, vec2(x + 62.0 + wa, at.y + 11.0), 28.0, Align::Left, look::PAPER);
    let w = cx.fonts.width(Face::Bold, difficulty.name(), 26.0) + 21.0;
    theme::tag(c, &mut cx.fonts, difficulty.name(), vec2(r.x + 20.0 - w, at.y - 16.0), 26.0);
}

pub struct CampaignScreen {
    campaign: Campaign,
    club: usize,
    /// Those of the club, with the stars that open them.
    sets: Vec<(Set, u32)>,
    songs: Vec<Vec<Song>>,
    list: List,
    mixes: List,
    /// The mixes are being chosen from, not the sets.
    inside: bool,
    /// The set that is being played.
    playing: Option<usize>,
    /// In the whole campaign, on the chosen difficulty.
    stars: u32,
    /// What just opened, one after another.
    news: VecDeque<String>,
    news_t: Timeline,
    problem: Option<String>,
    t: Timeline,
    clicked: bool,
    previews: bool,
    /// The set and mix that are heard, and how long they are chosen already.
    chosen: (usize, usize),
    still: Timeline,
    preview: Option<Loading>,
    previewed: bool,
    /// Something has been heard, so the menu music stays off.
    heard: bool,
    dice: Dice,
}

impl CampaignScreen {
    pub fn new(campaign: Campaign, club: usize, cx: &mut Cx) -> Self {
        let place = &campaign.clubs[club];
        let sets: Vec<_> = place.sets.iter().map(|s| (s.clone(), place.needs.max(s.needs))).collect();
        let find = |id: &String| cx.library.songs.iter().find(|s| s.id == *id).cloned();
        let songs = sets.iter().map(|s| s.0.mixes.iter().filter_map(find).collect()).collect();
        let stars = cx.progress.total(&campaign, cx.settings.difficulty);
        let mut screen = Self {
            list: List::new(sets.len()),
            mixes: List::new(1),
            sets,
            songs,
            campaign,
            club,
            inside: false,
            playing: None,
            stars,
            news: VecDeque::new(),
            news_t: Timeline::default(),
            problem: None,
            t: Timeline::default(),
            clicked: false,
            previews: !cx.offline,
            chosen: (usize::MAX, 0),
            still: Timeline::default(),
            preview: None,
            previewed: false,
            heard: false,
            dice: Dice::new(host_time().to_bits() as u32),
        };
        // Where the player left off: the first open set with something left to do.
        let next = (0..screen.sets.len()).find(|&i| screen.open(i) && screen.left(cx, i).is_some());
        screen.list.jump(next.unwrap_or(0));
        screen.show_set(cx);
        screen
    }

    /// For films: with previews.
    pub fn heard(mut self) -> Self {
        self.previews = true;
        self
    }

    /// For films: as if somebody came back from a battle that they won.
    pub fn won(mut self, cx: &mut Cx, set: usize) -> Self {
        let song = self.sets[set].0.mixes[0].clone();
        cx.finished = vec![Finished { song, difficulty: cx.settings.difficulty, stars: 5, won: Some(true) }];
        self.list.jump(set);
        self.show_set(cx);
        self.playing = Some(set);
        // The progress of a film has a file of its own.
        let offline = std::mem::replace(&mut cx.offline, false);
        self.collect(cx);
        cx.offline = offline;
        self
    }

    fn set(&self) -> &Set {
        &self.sets[self.list.index].0
    }

    fn open(&self, set: usize) -> bool {
        self.stars >= self.sets[set].1
    }

    fn earned(&self, cx: &Cx, set: usize, mix: usize) -> Option<u32> {
        let set = &self.sets[set].0;
        cx.progress.stars(&self.campaign, &set.id, &set.mixes[mix], cx.settings.difficulty)
    }

    /// The first mix of a set that was not finished yet.
    fn left(&self, cx: &Cx, set: usize) -> Option<usize> {
        (0..self.sets[set].0.mixes.len()).find(|&m| self.earned(cx, set, m).is_none())
    }

    /// Puts the mixes of the selected set on the right board.
    fn show_set(&mut self, cx: &Cx) {
        self.mixes = List::new(self.set().mixes.len());
        self.mixes.jump(self.left(cx, self.list.index).unwrap_or(0));
        self.problem = None;
    }

    /// How strong an opponent is: later ones are better.
    fn level(&self, set: usize) -> f32 {
        let last = self.campaign.sets().map(|s| s.2).max().unwrap_or(1).max(1);
        0.25 + 0.65 * self.sets[set].1 as f32 / last as f32
    }

    /// Previews the chosen mix, or any one of the chosen set.
    fn update_preview(&mut self, cx: &mut Cx) {
        let set = self.list.index;
        if self.chosen.0 != set || (self.inside && self.chosen.1 != self.mixes.index) {
            let any = (self.dice.unit() * self.songs[set].len() as f32) as usize;
            self.chosen = (set, if self.inside { self.mixes.index } else { any });
            self.silence(cx, 0.25);
        }
        if self.previewed || self.still.t < SETTLE || !self.previews {
            return;
        }
        let Some(song) = self.songs[set].get(self.chosen.1) else { return };
        match &self.preview {
            None => self.preview = Some(load_music(song, None, cx.audio.sample_rate())),
            Some(rx) => {
                let Ok(result) = rx.try_recv() else { return };
                match result {
                    Ok(music) => {
                        // Disc previews have already been cut at their loop start.
                        let at = music.around.map_or(song.file.preview, |(start, _)| start);
                        cx.audio.play(Arc::new(music), at, 0.25);
                        cx.audio.effect(None);
                        cx.audio.stem_gains([1.0; 4]);
                        self.heard = true;
                    }
                    Err(e) => log::warn!("preview {}: {e:#}", song.id),
                }
                (self.previewed, self.preview) = (true, None);
            }
        }
    }

    /// Ends the preview, or the wait for it.
    fn silence(&mut self, cx: &mut Cx, fade: f32) {
        self.still.restart();
        self.preview = None;
        if std::mem::take(&mut self.previewed) {
            cx.audio.stop(fade);
        }
    }

    /// Whether there is a mix to choose.
    fn choice(&self) -> bool {
        self.set().kind != SetKind::Megamix && self.set().mixes.len() > 1
    }

    /// Whether green plays right away. A battle in a set with others is chosen first.
    fn direct(&self) -> bool {
        self.inside || self.set().mixes.len() == 1 || matches!(self.set().kind, SetKind::Mixes | SetKind::Megamix)
    }

    /// Plays the whole set, or from the chosen mix on.
    fn start(&mut self, cx: &mut Cx) -> Go {
        let index = self.list.index;
        let (set, songs) = (&self.sets[index].0, &self.songs[index]);
        // A megamix always starts with its first part.
        let mix = if self.inside && set.kind != SetKind::Megamix { self.mixes.index } else { 0 };
        let Some(song) = songs.get(mix) else { return Go::Stay };
        let difficulty = nearest(song, cx.settings.difficulty);
        let mode = match set.kind {
            SetKind::CheckpointBattle => Some(Mode::Checkpoint),
            SetKind::DjBattle => Some(Mode::DjBattle),
            _ => None,
        };
        let screen: anyhow::Result<Box<dyn Screen>> = match mode {
            Some(mode) => {
                let player =
                    |name: &str, control| Player { name: name.to_uppercase(), difficulty, control, power: None };
                let rival = set.opponent.as_deref().unwrap_or("COMPUTER");
                let players =
                    [player(&cx.settings.player, Control::Any), player(rival, Control::Cpu(self.level(index)))];
                Duel::new(cx, song, Setup { mode, players }).map(|d| Box::new(d) as _)
            }
            None => {
                let power = self.power(cx);
                let play = Play::new(cx, song, difficulty, PlayMode::Player);
                play.map(|p| Box::new(p.powered(power).then(cx, &songs[mix + 1..])) as _)
            }
        };
        match screen {
            Ok(screen) => {
                cx.save_settings();
                cx.finished.clear();
                self.playing = Some(index);
                // The play screen brings the record to a stop.
                (self.preview, self.previewed) = (None, false);
                Go::Push(screen)
            }
            Err(e) => {
                self.problem = Some(e.to_string());
                Go::Stay
            }
        }
    }

    /// The power deck of the player. They belong to the second game.
    fn power(&self, cx: &Cx) -> Option<Power> {
        power(cx).filter(|_| self.campaign.game == 2)
    }

    /// The power decks of this campaign that are unlocked.
    fn powers(&self, cx: &Cx) -> Vec<Power> {
        let has = self.campaign.decks.iter().filter(|d| cx.progress.finished(&self.campaign, &d.set));
        has.map(|d| d.power).collect()
    }

    /// Takes over what was played in a set.
    fn collect(&mut self, cx: &mut Cx) {
        let Some(index) = self.playing.take() else { return };
        let (before, chosen) = (self.stars, cx.settings.difficulty);
        let had = self.powers(cx);
        let set = &self.sets[index].0;
        for Finished { song, difficulty, stars, won } in std::mem::take(&mut cx.finished) {
            // A battle has to be won.
            if won == Some(false) || !set.mixes.contains(&song) || cx.offline {
                continue;
            }
            // A mix without the chosen difficulty was played on the nearest one.
            let there = self.songs[index].iter().find(|s| s.id == song);
            let difficulty = if there.is_some_and(|s| nearest(s, chosen) == difficulty) { chosen } else { difficulty };
            if let Err(e) = cx.progress.add(&self.campaign, &set.id, &song, difficulty, stars) {
                log::error!("campaign progress could not be saved: {e}");
                self.problem = Some(format!("Progress could not be saved: {e}"));
            }
        }
        self.stars = cx.progress.total(&self.campaign, chosen);
        let (here, stars) = (self.club, self.stars);
        let new = |needs: u32| needs > before && needs <= stars;
        let clubs = self.campaign.clubs.iter().enumerate();
        let (venues, known): (Vec<_>, Vec<_>) = clubs.partition(|(_, club)| new(club.needs));
        // A new venue says enough about what is in it.
        let sets = known.iter().flat_map(|&(i, club)| {
            let sets = club.sets.iter().filter(|s| new(s.needs));
            sets.map(move |s| if i == here { s.name.clone() } else { format!("{} IN {}", s.name, club.name) })
        });
        let sets: Vec<String> = sets.collect();
        let sets = match &sets[..] {
            [] => None,
            [name] => Some(format!("NEW SET: {name}")),
            all => Some(format!("{} NEW SETS", all.len())),
        };
        let venues = venues.into_iter().map(|(_, v)| format!("NEW VENUE: {}", v.name));
        let decks = self.powers(cx).into_iter().filter(|p| !had.contains(p));
        self.news = decks.map(|p| format!("UNLOCKED: {}", power_name(p))).chain(venues).chain(sets).collect();
        self.news_t.restart();
        match self.left(cx, index) {
            Some(mix) => self.mixes.index = mix,
            None => self.inside = false,
        }
    }
}

/// The nearest difficulty that a song has.
pub fn nearest(song: &Song, d: Difficulty) -> Difficulty {
    song.file.charts.keys().copied().min_by_key(|&k| (k as i32 - d as i32).abs()).unwrap_or(d)
}

impl Screen for CampaignScreen {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.inside {
            self.mixes.nav(cx, nav);
        } else if self.list.nav(cx, nav) {
            self.show_set(cx);
        }
        match nav {
            Nav::Confirm | Nav::Start => {
                if !self.open(self.list.index) {
                    cx.play_sfx(|s| &s.miss);
                    return Go::Stay;
                }
                cx.play_sfx(|s| &s.confirm);
                if self.direct() {
                    return self.start(cx);
                }
                self.inside = true;
            }
            Nav::Right if !self.inside && self.open(self.list.index) && self.choice() => {
                cx.play_sfx(|s| &s.confirm);
                self.inside = true;
            }
            Nav::Alt if !self.campaign.decks.is_empty() => {
                cx.play_sfx(|s| &s.confirm);
                return Go::Push(Box::new(PowerDecks::new(self.campaign.clone())));
            }
            Nav::Back | Nav::Left if self.inside => {
                self.inside = false;
                cx.play_sfx(|s| &s.back);
            }
            Nav::Back => {
                self.silence(cx, 0.4);
                return pop(cx);
            }
            _ => {}
        }
        Go::Stay
    }

    fn quiet(&self) -> bool {
        self.heard
    }

    fn resume(&mut self, cx: &mut Cx) {
        self.still.restart();
        self.t.restart();
        self.collect(cx);
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        self.mixes.tick(dt);
        self.news_t.tick(dt);
        if self.news_t.t > NEWS {
            self.news.pop_front();
            self.news_t.restart();
        }
        self.still.tick(dt);
        self.update_preview(cx);
        if std::mem::take(&mut self.clicked) { self.nav(cx, Nav::Confirm) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let (x, w) = (124.0, 800.0);
        cx.street.label = theme::difficulty(cx.settings.difficulty);
        if self.previewed
            && cx.audio.clock().running()
            && let Some(song) = self.songs[self.chosen.0].get(self.chosen.1)
        {
            let offset = if song.on_disc() { song.file.preview } else { 0.0 };
            cx.street.hear(song.file.tempo.beat(offset + cx.audio.clock().at(host_time())));
        }
        let club = &self.campaign.clubs[self.club].name;
        let title = if club.is_empty() { self.campaign.name().to_uppercase() } else { club.clone() };
        let most = self.campaign.sets().map(|(_, s, _)| s.mixes.len() as u32 * 5).sum();
        let (stars, difficulty) = (self.stars, cx.settings.difficulty);
        look::board(cx, c, Spot::Songs, (x, w), &title, 0.15, &t, |cx, c| {
            self.draw_sets(cx, c, Rect::new(x + 10.0, 306.0, w - 20.0, SET_PITCH * SETS as f32));
            total(cx, c, vec2(x + w - 150.0, 236.0), stars, most, difficulty);
        });
        let how = Hang::new(-0.16, t.ease(0.08, 0.6, Ease::OutQuint));
        look::hang(cx, c, vec2(1410.0, 600.0), how, |cx, c| self.draw_mixes(cx, c));
        if let Some(text) = self.news.front() {
            let t = self.news_t;
            let at = vec2(960.0, 150.0);
            let far = 1.0 - t.ease(0.5, 0.2, Ease::OutQuint);
            let out = t.ease(NEWS - 0.4, 0.4, Ease::InCubic);
            look::raised(c, at, 60.0 + 700.0 * far, |c| {
                c.fade((1.0 - far) * (1.0 - out)).rotate_at(at, -0.03);
                let (text, size) = theme::shrink(&mut cx.fonts, Face::Poster, text, 62.0, 36.0, 1500.0);
                look::stamp(c, &mut cx.fonts, &text, at, size, 13.0);
            });
        }
        let mut hints = vec![];
        if self.open(self.list.index) {
            hints.push((if self.direct() { "PLAY" } else { "SELECT" }, theme::GREEN, "Enter"));
        }
        hints.push(("BACK", theme::RED, "Esc"));
        if !self.campaign.decks.is_empty() {
            hints.push(("POWER DECKS", theme::BLUE, look::BLUE_KEY));
        }
        if !self.inside && self.open(self.list.index) && self.choice() {
            hints.push(("MIXES", Color::WHITE, "Right"));
        }
        look::hints(cx, c, &hints);
    }
}

fn kind_name(set: &Set) -> String {
    match set.kind {
        SetKind::Mixes => match set.mixes.len() {
            1 => "1 mix".into(),
            n => format!("{n} mixes"),
        },
        SetKind::Megamix => "Megamix".into(),
        SetKind::CheckpointBattle => "Checkpoint battle".into(),
        SetKind::DjBattle => "DJ battle".into(),
    }
}

/// What kind of set it is, as far as its name does not say so.
fn about(set: &Set) -> String {
    let kind = kind_name(set);
    if set.name.contains(&kind.to_uppercase()) { String::new() } else { kind }
}

/// How many stars open something that is closed, ending at `right`.
pub(super) fn draw_closed(cx: &mut Cx, c: &mut Canvas, right: Vec2, needs: u32, near: f32) {
    let ink = rgb(0xa79c8c).mix(Color::WHITE, near);
    let at = right + vec2(0.0, 11.0);
    let w = c.text(&mut cx.fonts, Face::Bold, &needs.to_string(), at, 32.0, Align::Right, ink);
    c.star(right - vec2(w + 22.0, 0.0), 13.0, look::ACID.scale(0.75 + 0.25 * near));
    lock(c, right - vec2(w + 72.0, 0.0), 30.0, ink);
}

/// Stars out of how many, ending at `right`.
pub(super) fn draw_earned(cx: &mut Cx, c: &mut Canvas, right: Vec2, (stars, most): (u32, u32), done: bool, near: f32) {
    let (y, dust) = (right.y + 11.0, look::DUST.mix(Color::WHITE, near));
    let b = format!(" / {most}");
    let wb = c.text(&mut cx.fonts, Face::Bold, &b, vec2(right.x, y), 25.0, Align::Right, dust);
    let ink = if done { look::ACID } else { look::PAPER.mix(Color::WHITE, near) };
    let a = vec2(right.x - wb, y);
    let wa = c.text(&mut cx.fonts, Face::Bold, &stars.to_string(), a, 34.0, Align::Right, ink);
    let at = right - vec2(wa + wb + 24.0, 0.0);
    if done {
        c.star(at, 15.0, Paint::from(look::ACID).glow(8.0, look::ACID.fade(0.35)));
    } else {
        c.star(at, 14.0, Paint::none().stroke(2.0, rgb(0x8a7f88).mix(Color::WHITE, near)));
    }
}

/// A closed lock.
pub(super) fn lock(c: &mut Canvas, at: Vec2, size: f32, color: Color) {
    let body = Rect::centered(at + vec2(0.0, size * 0.22), size, size * 0.74);
    let bow = Rect::centered(at + vec2(0.0, -size * 0.20), size * 0.60, size * 0.80);
    c.rect(bow, size * 0.30, Paint::none().stroke(size * 0.15, color));
    c.rect(body, size * 0.10, color);
    c.circle(body.center(), size * 0.11, look::INK);
}

impl CampaignScreen {
    /// The power deck that a set gives.
    fn draw_reward(&self, cx: &mut Cx, c: &mut Canvas, set: usize, r: Rect, k: f32) {
        let id = &self.sets[set].0.id;
        let Some(deck) = self.campaign.decks.iter().find(|d| d.set == *id) else { return };
        let has = cx.progress.finished(&self.campaign, id);
        c.rect(r, 0.0, Paint::horizontal(rgba(0x0b080c, 0.80), rgba(0x0b080c, 0.55)));
        c.rect(Rect { w: 7.0, ..r }, 0.0, look::ACID.scale(if has { 1.0 } else { 0.6 }));
        c.fade(k);
        let y = r.center().y;
        let w = c.text(&mut cx.fonts, Face::Bold, "REWARD", vec2(r.x + 26.0, y + 9.0), 25.0, Align::Left, look::DUST);
        let right = r.right() - 22.0;
        if has {
            c.star(vec2(right - 14.0, y), 15.0, Paint::from(look::ACID).glow(8.0, look::ACID.fade(0.35)));
        } else {
            lock(c, vec2(right - 12.0, y), 27.0, rgb(0xa79c8c));
        }
        let color = if has { look::ACID } else { look::PAPER };
        let at = vec2(r.x + 26.0 + w + 20.0, y + 11.0);
        theme::label(c, &mut cx.fonts, power_name(deck.power), at, 31.0, Align::Left, color);
    }

    fn draw_sets(&mut self, cx: &mut Cx, c: &mut Canvas, view: Rect) {
        let scroll = self.list.scroll(SETS) * SET_PITCH;
        if !self.inside {
            let before = self.list.index;
            self.clicked |= self.list.mouse(cx, view, view.y - scroll, SET_PITCH);
            if self.list.index != before {
                self.show_set(cx);
            }
        }
        let this = &*self;
        c.scope(|c| {
            c.clip(Rect::new(view.x - 6.0, view.y - 8.0, view.w + 12.0, view.h + 16.0));
            c.translate(0.0, view.y - scroll);
            // The mark is on the other board while a mix is being chosen.
            if this.inside {
                let y = this.list.index as f32 * SET_PITCH;
                let r = Rect::new(view.x + 6.0, y, view.w - 24.0, SET_PITCH - 6.0);
                c.rect(r, 2.0, Paint::from(rgb(0x2c2230)).stroke(2.0, look::PINK));
            }
            let first = (scroll / SET_PITCH) as usize;
            let shown = |i: usize| (first..first + SETS + 2).contains(&i);
            let row = Rect::new(view.x + 6.0, 0.0, view.w - 24.0, SET_PITCH);
            let draw = |c: &mut Canvas, cx: &mut Cx, i: usize, r: Rect, near: f32| {
                let k = this.t.stagger(i.saturating_sub(first), 0.14, 0.04, 0.35, Ease::OutQuint);
                c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                this.draw_set(cx, c, i, r, near);
            };
            if this.inside {
                (0..this.sets.len()).filter(|&i| shown(i)).for_each(|i| {
                    let r = Rect::new(row.x, row.y + i as f32 * row.h, row.w, row.h - 6.0);
                    c.scope(|c| draw(c, cx, i, r, 0.0));
                });
            } else {
                look::rows(c, cx, &this.list, row, this.sets.len(), shown, draw);
            }
        });
        look::scrollbar(c, view, SET_PITCH * self.sets.len() as f32, scroll);
    }

    fn draw_set(&self, cx: &mut Cx, c: &mut Canvas, i: usize, r: Rect, near: f32) {
        let (set, needs) = &self.sets[i];
        let open = self.open(i);
        let shade = if open { 1.0 } else { 0.55 };
        let left = r.x + 26.0;
        let mut about = about(set);
        // Some are named after their opponent already.
        if let Some(rival) = set.opponent.as_ref().filter(|r| !set.name.contains(r.as_str())) {
            about = [about, format!("vs {rival}")].join("   ").trim().to_owned();
        }
        let name = cx.fonts.fit(Face::Bold, &set.name, 36.0, r.w - 240.0);
        let color = look::PAPER.scale(0.85 * shade).mix(Color::WHITE, near);
        let y = r.y + if about.is_empty() { 58.0 } else { 43.0 };
        theme::label(c, &mut cx.fonts, &name, vec2(left, y), 36.0, Align::Left, color);
        let about = cx.fonts.fit(Face::Regular, &about, 24.0, r.w - 240.0);
        let color = rgb(0x9a8f90).scale(shade).mix(rgb(0xffd2f0), near);
        c.text(&mut cx.fonts, Face::Regular, &about, vec2(left, r.y + 75.0), 24.0, Align::Left, color);
        let right = vec2(r.right() - 26.0, r.center().y);
        if !open {
            return draw_closed(cx, c, right, *needs, near);
        }
        let earned = (0..set.mixes.len()).filter_map(|m| self.earned(cx, i, m)).sum();
        draw_earned(cx, c, right, (earned, set.mixes.len() as u32 * 5), self.left(cx, i).is_none(), near);
    }

    fn draw_mixes(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let index = self.list.index;
        let r = Rect::new(1000.0, 236.0, 800.0, 780.0);
        let (color, _) = look::accent(Spot::Songs);
        look::slab(c, r, color, 23.0);
        let (set, needs) = self.sets[index].clone();
        let k = Ease::OutQuint.at(self.list.since / 0.3);
        // The mix that is selected, or heard, on its sleeve.
        let mix = if self.previewed && !self.inside { self.chosen.1 } else { self.mixes.index };
        let mix = mix.min(self.songs[index].len().saturating_sub(1));
        let cover = Rect::centered(vec2(r.x + 122.0, r.y + 142.0), 184.0, 184.0);
        let song = self.songs[index].get(mix).map(|s| s.id.clone());
        look::raised(c, cover.center(), 40.0, |c| {
            c.rotate_at(cover.center(), -0.05);
            look::sleeve(
                c,
                cover,
                song.as_deref(),
                0.5 * k,
                cx.clock * 3.49,
                theme::difficulty(cx.settings.difficulty),
            );
        });
        let x = r.x + 340.0;
        let room = r.right() - 30.0 - x;
        let (name, size) = theme::shrink(&mut cx.fonts, Face::Poster, &set.name, 60.0, 34.0, room);
        look::letters(c, &mut cx.fonts, &name, vec2(x, r.y + 112.0), size, Align::Left, Color::WHITE);
        let about = about(&set);
        c.text(&mut cx.fonts, Face::Regular, &about, vec2(x, r.y + 154.0), 29.0, Align::Left, look::ACID);
        if let Some(rival) = &set.opponent {
            let (text, size) = theme::shrink(&mut cx.fonts, Face::Bold, &format!("VS {rival}"), 38.0, 26.0, room);
            let orange = crate::highway::palette::TEAMS[1].mix(Color::WHITE, 0.15);
            c.text(&mut cx.fonts, Face::Bold, &text, vec2(x, r.y + 204.0), size, Align::Left, orange);
        }
        if let Some(power) = self.power(cx).filter(|_| set.opponent.is_none()) {
            let w = cx.fonts.width(Face::Poster, power_name(power), 30.0);
            draw_power(cx, c, power, vec2(x + w / 2.0 + 33.0, r.y + 210.0), 30.0);
        }

        let view = Rect::new(r.x + 10.0, r.y + 258.0, r.w - 20.0, MIX_PITCH * MIXES as f32);
        self.draw_reward(cx, c, index, Rect::new(r.x + 16.0, view.bottom() + 8.0, r.w - 32.0, 66.0), k);
        if !self.open(index) {
            let m = view.center();
            lock(c, m + vec2(0.0, -70.0), 110.0, rgb(0x6d6268));
            let text = format!("{} more stars", needs.saturating_sub(self.stars));
            theme::label(c, &mut cx.fonts, &text, m + vec2(0.0, 60.0), 40.0, Align::Center, look::PAPER);
            return;
        }
        let scroll = self.mixes.scroll(MIXES) * MIX_PITCH;
        if self.choice() {
            let before = self.mixes.index;
            // Clicking a mix also goes over to this board.
            let clicked = self.mixes.mouse(cx, view, view.y - scroll, MIX_PITCH);
            if !self.inside && !clicked {
                self.mixes.index = before;
            }
            if clicked {
                self.inside = true;
                self.clicked = true;
            }
        }
        let this = &*self;
        c.scope(|c| {
            c.clip(Rect::new(view.x - 6.0, view.y - 6.0, view.w + 12.0, view.h + 12.0));
            c.translate(0.0, view.y - scroll);
            let row = Rect::new(view.x + 6.0, 0.0, view.w - 24.0, MIX_PITCH);
            let draw = |c: &mut Canvas, cx: &mut Cx, i: usize, at: Rect, near: f32| {
                c.fade(k).translate(30.0 * (1.0 - k), 0.0);
                let near = if this.inside { near } else { 0.0 };
                let Some(song) = this.songs[index].get(i) else { return };
                let left = at.x + 22.0;
                let title = cx.fonts.fit(Face::Bold, &song.file.title(), 32.0, at.w - 250.0);
                let color = look::PAPER.scale(0.88).mix(Color::WHITE, near);
                theme::label(c, &mut cx.fonts, &title, vec2(left, at.y + 37.0), 32.0, Align::Left, color);
                let artist = cx.fonts.fit(Face::Regular, &song.file.artist(), 22.0, at.w - 250.0);
                let color = rgb(0x9a8f90).mix(rgb(0xffd2f0), near);
                c.text(&mut cx.fonts, Face::Regular, &artist, vec2(left, at.y + 65.0), 22.0, Align::Left, color);
                let earned = this.earned(cx, index, i);
                for s in 0..5 {
                    let at = vec2(at.right() - 158.0 + 33.0 * s as f32, at.center().y);
                    let lit = earned.is_some_and(|e| e > s);
                    let empty = if earned.is_some() { rgb(0xa08f58) } else { rgb(0x6a5f68).mix(rgb(0xe08ac8), near) };
                    c.star(at, 14.0, if lit { look::ACID.into() } else { Paint::none().stroke(1.8, empty) });
                }
            };
            if this.inside {
                look::rows(c, cx, &this.mixes, row, set.mixes.len(), |_| true, draw);
            } else {
                for i in 0..set.mixes.len() {
                    let at = Rect::new(row.x, row.y + i as f32 * row.h, row.w, row.h - 6.0);
                    c.scope(|c| draw(c, cx, i, at, 0.0));
                }
            }
        });
        look::scrollbar(c, view, MIX_PITCH * set.mixes.len() as f32, scroll);
        if let Some(problem) = &self.problem {
            let text = cx.fonts.fit(Face::Regular, problem, 24.0, r.w - 40.0);
            c.text(&mut cx.fonts, Face::Regular, &text, vec2(r.x + 24.0, r.y + 252.0), 24.0, Align::Left, theme::RED);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use djc_song::Club;

    #[test]
    fn a_set_is_played_as_a_whole_or_from_a_mix_on() {
        let root = std::env::temp_dir().join(format!("djclone-set-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        cx.library.songs = vec![song; 3];
        cx.library.songs.iter_mut().enumerate().for_each(|(i, s)| s.id = format!("mix-{i}"));
        let set = |kind| Set {
            id: "set".into(),
            name: "SET".into(),
            needs: 0,
            kind,
            mixes: (0..3).map(|i| format!("mix-{i}")).collect(),
            opponent: None,
        };
        let sets = vec![set(SetKind::Mixes), set(SetKind::DjBattle)];
        let campaign = Campaign { game: 1, clubs: vec![Club { sets, ..Default::default() }], decks: vec![] };
        let mut s = CampaignScreen::new(campaign, 0, &mut cx);
        // Any mix of the set is heard, then the chosen one.
        s.previews = true;
        let hear = |s: &mut CampaignScreen, cx: &mut Cx| {
            let limit = host_time() + 5.0;
            s.update(cx, 0.01);
            assert!(!s.previewed);
            while !s.previewed {
                assert!(host_time() < limit);
                std::thread::sleep(std::time::Duration::from_millis(5));
                s.update(cx, 0.05);
            }
            s.chosen
        };
        assert!(hear(&mut s, &mut cx).1 < 3 && s.quiet());
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_)) && !s.inside, "the whole set");
        s.nav(&mut cx, Nav::Right);
        assert!(s.inside);
        for mix in [1, 2] {
            s.nav(&mut cx, Nav::Down);
            assert_eq!(hear(&mut s, &mut cx), (0, mix));
        }
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_)));
        s.nav(&mut cx, Nav::Left);
        s.nav(&mut cx, Nav::Down);
        assert!(!s.direct(), "one battle is chosen");
        _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn stars_open_sets_and_a_lost_battle_earns_none() {
        let root = std::env::temp_dir().join(format!("djclone-campaign-{}", std::process::id()));
        let song = crate::capture::sampler_song(&root.join("songs")).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        let set = |id: &str, needs, kind| Set {
            id: id.into(),
            name: id.to_uppercase(),
            needs,
            kind,
            mixes: vec![song.id.clone()],
            opponent: Some("RIVAL".into()),
        };
        let sets = vec![
            set("one", 0, SetKind::Mixes),
            set("two", 3, SetKind::CheckpointBattle),
            set("three", 4, SetKind::Mixes),
        ];
        let deck = |power, set: &str| djc_song::PowerDeck { power, set: set.into() };
        let decks = vec![deck(Power::TapMaster, "one"), deck(Power::Rewind, "two")];
        let campaign = Campaign { game: 2, clubs: vec![Club { sets, ..Default::default() }], decks };
        cx.settings.difficulty = Difficulty::Hard;
        let mut s = CampaignScreen::new(campaign, 0, &mut cx);
        // A closed set does not start.
        s.nav(&mut cx, Nav::Down);
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Stay));
        s.nav(&mut cx, Nav::Up);
        assert!(matches!(s.nav(&mut cx, Nav::Confirm), Go::Push(_)));
        // Writes to its own folder only.
        cx.offline = false;
        let mut finish = |s: &mut CampaignScreen, stars, won| {
            cx.finished = vec![Finished { song: song.id.clone(), difficulty: Difficulty::Hard, stars, won }];
            s.playing = Some(s.list.index);
            s.resume(&mut cx);
        };
        finish(&mut s, 3, None);
        assert_eq!((s.stars, s.open(1), s.open(2)), (3, true, false));
        assert_eq!(s.news, ["UNLOCKED: TAP MASTER", "NEW SET: TWO"]);
        s.list.index = 1;
        finish(&mut s, 5, Some(false));
        assert_eq!((s.stars, s.news.is_empty()), (3, true));
        finish(&mut s, 2, Some(true));
        assert_eq!((s.stars, s.open(2)), (5, true));
        assert_eq!(s.news[0], "UNLOCKED: REWIND", "only a battle that is won gives something");
        assert!(s.level(2) > s.level(0));
        assert!(matches!(s.nav(&mut cx, Nav::Alt), Go::Push(_)), "the power decks");
        // It goes on where the player stopped.
        cx.offline = true;
        cx.progress = djc_song::Progress::open(&root.join("userdata/campaign.json"));
        let again = CampaignScreen::new(s.campaign.clone(), 0, &mut cx);
        assert_eq!((again.list.index, again.stars), (2, 5));
        _ = std::fs::remove_dir_all(root);
    }
}
