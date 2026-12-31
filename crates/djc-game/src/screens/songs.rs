mod alphabet;

use super::campaign::nearest;
use super::duel::{Control, Duel, Setup};
use super::{List, Mode, Play, Scores};
use crate::app::{Cx, Go, Loading, Nav, Screen, load_music};
use crate::highway::palette::TEAMS;
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use alphabet::{Alphabet, Dial, Wheel};
use djc_core::Difficulty;
use djc_input::{Event, Kind, PS3_SLOT, Source};
use djc_song::Song;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Paint, Pattern, Rect, rgb, rgba, vec2};
use std::sync::Arc;

/// Seconds before a preview loads, so scrolling stays cheap.
const SETTLE: f32 = 0.2;
const VISIBLE: usize = 7;
const PITCH: f32 = 88.0;
const HEADER: f32 = 42.0;
const HEIGHT: f32 = PITCH * VISIBLE as f32 + HEADER * 2.0;

/// Section headings take up space but are never selectable. The top one stays
/// pinned until the next heading scrolls up to replace it.
struct Section {
    title: &'static str,
    rows: std::ops::Range<usize>,
    top: f32,
}

impl Section {
    fn bottom(&self) -> f32 {
        self.top + HEADER + self.rows.len() as f32 * PITCH
    }

    fn heading(&self, scroll: f32) -> f32 {
        self.top.max(scroll).min(self.bottom() - HEADER)
    }

    fn hit(&self, scroll: f32, y: f32) -> Option<usize> {
        if y < self.heading(scroll) + HEADER || y >= self.bottom() {
            return None;
        }
        let index = ((y - self.top - HEADER) / PITCH) as usize;
        let top = self.top + HEADER + index as f32 * PITCH;
        (top < scroll + HEIGHT - PITCH * 0.5).then_some(self.rows.start + index)
    }
}

fn sections(titles: impl Iterator<Item = &'static str>) -> Vec<Section> {
    let mut groups: Vec<Section> = Vec::new();
    for (i, title) in titles.enumerate() {
        if let Some(last) = groups.last_mut()
            && last.title == title
        {
            last.rows.end += 1;
        } else {
            let top = groups.last().map_or(0.0, Section::bottom);
            groups.push(Section { title, rows: i..i + 1, top });
        }
    }
    groups
}

struct Row {
    song: Song,
    /// Difficulty, level, and the chart fingerprint or why it cannot be read.
    charts: Vec<(Difficulty, u8, Result<u64, String>)>,
}

pub struct SongSelect {
    songs: Vec<Row>,
    sections: Vec<Section>,
    alphabet: Alphabet,
    dials: [Dial; PS3_SLOT as usize + 1],
    // Sub-step travel belongs to this song and this controller only.
    fader_travel: [f32; PS3_SLOT as usize + 1],
    wheel: Wheel,
    previews: bool,
    list: List,
    t: Timeline,
    still: Timeline,
    preview: Option<Loading>,
    playing: Option<usize>,
    message: Option<String>,
    clicked: bool,
    /// A preview has played, so keep the menu music off between songs.
    heard: bool,
    /// The mix is for a battle.
    battle: Option<Setup>,
    /// The device that spoke last.
    last: Option<Source>,
}

fn unreadable(errors: &[djc_song::SongError]) -> Option<String> {
    let first = errors.first()?;
    Some(match errors.len() {
        1 => format!("A song could not be read. {first}"),
        n => format!("{n} songs could not be read. {first}"),
    })
}

impl SongSelect {
    /// Chooses a mix for a battle.
    pub fn for_battle(cx: &mut Cx, setup: Setup) -> Self {
        let mode = setup.mode;
        let mut screen = Self::with(cx, |song| mode != djc_core::battle::Mode::DjBattle || song.is_battle_mix());
        screen.battle = Some(setup);
        screen
    }

    pub fn new(cx: &mut Cx) -> Self {
        Self::with(cx, |_| true)
    }

    fn with(cx: &mut Cx, wanted: impl Fn(&Song) -> bool) -> Self {
        if !cx.offline {
            // Songs may have been added since the start.
            cx.library = djc_song::Library::for_game(&cx.root.join("songs"));
        }
        let songs: Vec<Row> = cx
            .library
            .songs
            .iter()
            .filter(|s| !s.is_bridge() && wanted(s))
            .map(|s| Row {
                charts: s
                    .file
                    .charts
                    .iter()
                    .map(|(&d, r)| (d, r.level, s.compiled(d).map(|c| c.1).map_err(|e| e.to_string())))
                    .collect(),
                song: s.clone(),
            })
            .collect();
        let sections = sections(songs.iter().map(|r| r.song.disc_game().unwrap_or("User songs")));
        let alphabet = Alphabet::new(&sections, songs.iter().map(|r| r.song.file.title()));
        Self {
            list: List::new(songs.len()),
            sections,
            alphabet,
            dials: Default::default(),
            fader_travel: Default::default(),
            wheel: Wheel::default(),
            previews: !cx.offline,
            songs,
            t: Timeline::default(),
            still: Timeline::default(),
            preview: None,
            playing: None,
            message: unreadable(&cx.library.errors),
            clicked: false,
            heard: false,
            battle: None,
            last: None,
        }
    }

    /// Film a menu selection with the real preview loader, without saving settings.
    pub fn for_film(cx: &mut Cx, song: usize, before: usize) -> Self {
        let mut screen = Self::new(cx);
        screen.start_at(&cx.library.songs[song].id, before);
        screen
    }

    /// For films: a few rows before a song, and with previews.
    pub fn start_at(&mut self, id: &str, before: usize) {
        self.previews = true;
        let row = self.songs.iter().position(|r| r.song.id == id).unwrap_or(0);
        self.list.jump(row.saturating_sub(before));
    }

    /// Whether a device belongs to the second player of a battle.
    fn second(&self, source: Source) -> bool {
        self.battle.as_ref().is_some_and(|b| b.players[1].control == Control::Device(source))
    }

    fn row(&self) -> Option<&Row> {
        self.songs.get(self.list.index)
    }

    /// The player's difficulty, or the nearest one this song has.
    fn chart(&self, cx: &Cx) -> Option<&(Difficulty, u8, Result<u64, String>)> {
        let want = cx.settings.difficulty as i32;
        self.row()?.charts.iter().min_by_key(|c| (c.0 as i32 - want).abs())
    }

    fn change_difficulty(&mut self, cx: &mut Cx, step: isize) {
        let Some(now) = self.chart(cx).map(|c| c.0) else { return };
        let charts = &self.row().expect("has a chart").charts;
        let i = charts.iter().position(|c| c.0 == now).unwrap();
        let next = i.saturating_add_signed(step).min(charts.len() - 1);
        if next != i {
            cx.settings.difficulty = charts[next].0;
            cx.play_sfx(|s| &s.tick);
        }
    }

    fn slide_difficulty(&mut self, cx: &mut Cx, slot: usize, delta: f32) {
        // Three steps fit in a full sweep, with a little room at both stops.
        // The menu always runs left to right, even on a mirrored highway.
        const STEP: f32 = 0.60;
        let delta = if cx.settings.input.flipped { -delta } else { delta };
        let travel = self.fader_travel[slot] + delta;
        let steps = (travel / STEP) as isize;
        if steps != 0 {
            cx.controller = Some(slot as u8);
            self.change_difficulty(cx, steps);
        }
        // Pushing against the first or last chart must not build up travel
        // that the player would have to undo when reversing direction.
        let Some(current) = self.chart(cx) else { return };
        let charts = &self.row().unwrap().charts;
        let end = if travel < 0.0 { charts.first() } else { charts.last() };
        self.fader_travel[slot] = if Some(current) == end { 0.0 } else { travel % STEP };
    }

    fn play(&mut self, cx: &mut Cx, mode: Mode) -> Go {
        let (Some(row), Some(d)) = (self.row(), self.chart(cx).map(|c| c.0)) else { return Go::Stay };
        let screen: anyhow::Result<Box<dyn Screen>> = match &self.battle {
            None => Play::new(cx, &row.song, d, mode).map(|p| Box::new(p) as _),
            Some(setup) => {
                let mut setup = setup.clone();
                let two = &mut setup.players[1];
                two.difficulty = if two.control.human() { nearest(&row.song, two.difficulty) } else { d };
                setup.players[0].difficulty = d;
                Duel::new(cx, &row.song, setup).map(|p| Box::new(p) as _)
            }
        };
        match screen {
            Ok(p) => {
                cx.save_settings();
                self.preview = None;
                self.playing = None;
                self.still.restart();
                Go::Push(p)
            }
            Err(e) => {
                self.message = Some(e.to_string());
                Go::Stay
            }
        }
    }

    fn jump(&mut self, cx: &mut Cx, row: usize) {
        if row == self.list.index {
            return;
        }
        self.list.index = row;
        // Don't sweep through dozens of unrelated titles when changing sections.
        if (self.list.position() - row as f32).abs() > VISIBLE as f32 {
            self.list.bar.snap(row as f32);
        }
        self.list.tick(0.0);
        self.list.since = 0.12;
        self.moved(cx);
        cx.play_sfx(|s| &s.tick);
    }

    fn letters(&mut self, cx: &mut Cx, steps: i32) {
        if steps != 0
            && let Some(row) = self.alphabet.step(self.list.index, steps)
        {
            self.alphabet.slide.show();
            self.jump(cx, row);
        }
    }

    /// After the selection changed.
    fn moved(&mut self, cx: &mut Cx) {
        self.fader_travel.fill(0.0);
        self.still.restart();
        self.message = None;
        // A preview still loading is dropped with its receiver.
        self.preview = None;
        if self.playing.take().is_some() {
            cx.audio.stop(0.25);
        }
    }

    fn update_preview(&mut self, cx: &mut Cx) {
        if self.playing == Some(self.list.index) || self.still.t < SETTLE || !self.previews {
            return;
        }
        let Some(row) = self.row() else { return };
        match &self.preview {
            None => self.preview = Some(load_music(&row.song, None, cx.audio.sample_rate())),
            Some(rx) => match rx.try_recv() {
                Ok(Ok(music)) => {
                    // Disc previews have already been cut at their loop start.
                    let at = music.around.map_or(row.song.file.preview, |(start, _)| start);
                    cx.audio.play(Arc::new(music), at, 0.25);
                    cx.audio.effect(None);
                    cx.audio.stem_gains([1.0; 4]);
                    self.playing = Some(self.list.index);
                    self.heard = true;
                    self.preview = None;
                }
                Ok(Err(e)) => {
                    log::warn!("preview {}: {e:#}", row.song.id);
                    self.message = Some(format!("{e:#}"));
                    self.playing = Some(self.list.index);
                    self.preview = None;
                }
                Err(_) => {}
            },
        }
    }
}

impl Screen for SongSelect {
    fn quiet(&self) -> bool {
        self.heard
    }

    fn input(&mut self, cx: &mut Cx, e: &Event) -> Go {
        self.last = Some(e.source);
        let second = self.second(e.source);
        if let Source::Pad(slot) = e.source
            && let Some(dial) = self.dials.get_mut(usize::from(slot))
        {
            match e.kind {
                Kind::Effects(value) => {
                    let steps = dial.turn(value);
                    if steps != 0 {
                        cx.controller = Some(slot);
                    }
                    self.letters(cx, steps);
                }
                // The second player's slider is not for the first one's chart.
                Kind::Fader { .. } if second => {}
                Kind::Fader { delta, .. } => self.slide_difficulty(cx, usize::from(slot), delta),
                Kind::Connected(_) => {
                    *dial = Dial::default();
                    self.fader_travel[usize::from(slot)] = 0.0;
                }
                _ => {}
            }
        }
        Go::Stay
    }

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.list.nav(cx, nav) {
            self.moved(cx);
        }
        match nav {
            Nav::Left | Nav::Right if self.last.is_some_and(|s| self.second(s)) => {
                let two = &mut self.battle.as_mut().expect("there is a second player").players[1];
                let step = if nav == Nav::Left { -1 } else { 1 };
                let i = (two.difficulty as usize).saturating_add_signed(step).min(Difficulty::ALL.len() - 1);
                two.difficulty = Difficulty::ALL[i];
                cx.play_sfx(|s| &s.tick);
            }
            Nav::Left | Nav::Right => {
                self.fader_travel.fill(0.0);
                self.change_difficulty(cx, if nav == Nav::Left { -1 } else { 1 });
            }
            Nav::Confirm | Nav::Start => return self.play(cx, Mode::Player),
            Nav::Alt if self.battle.is_none() => return self.play(cx, Mode::Demo),
            Nav::Select | Nav::Euphoria if self.battle.is_none() => {
                if let (Some(row), Some((d, _, Ok(id)))) = (self.row(), self.chart(cx)) {
                    let screen = Scores::new(row.song.clone(), *d, *id);
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(screen));
                }
            }
            Nav::Back => {
                self.preview = None;
                self.still.restart();
                cx.audio.stop(0.4);
                cx.save_settings();
                return super::pop(cx);
            }
            _ => {}
        }
        Go::Stay
    }

    fn resume(&mut self, _cx: &mut Cx) {
        self.dials = Default::default();
        self.fader_travel.fill(0.0);
        self.wheel = Wheel::default();
        self.alphabet.slide = Default::default();
        self.t.restart();
        self.still.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.still.tick(dt);
        self.list.tick(dt);
        self.alphabet.slide.tick(dt);
        self.update_preview(cx);
        if std::mem::take(&mut self.clicked) { self.play(cx, Mode::Player) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let (x, w) = (144.0, 820.0);
        // Consume the wheel before the list can use it for ordinary song rows.
        // The app centers the layout on wide and tall windows.
        let bounds = c.bounds();
        let wheel = cx.desk.wheel_over(bounds.shift((1920.0 - bounds.w) * 0.5, (1200.0 - bounds.h) * 0.5));
        if wheel != 0.0 {
            cx.controller = None;
            let steps = self.wheel.scroll(wheel);
            self.letters(cx, steps);
        }
        if let Some(ch) = self.chart(cx) {
            cx.street.label = theme::difficulty(ch.0);
        }
        if let (Some(row), true) = (self.row(), self.playing == Some(self.list.index) && cx.audio.clock().running()) {
            let offset = if row.song.on_disc() { row.song.file.preview } else { 0.0 };
            cx.street.hear(row.song.file.tempo.beat(offset + cx.audio.clock().at(djc_platform::host_time())));
        }
        look::board(cx, c, Spot::Songs, (x, w), "PICK A MIX", 0.15, &t, |cx, c| {
            if self.songs.is_empty() {
                let help = "Put folders or zip files in \"songs\", place a DJ Hero or DJ Hero 2 PS3 ISO beside the game, or make a mix with Edit.";
                let mut lines = vec!["No songs yet.".to_owned()];
                lines.extend(cx.fonts.wrap(Face::Regular, help, 32.0, w - 100.0));
                for (i, l) in lines.iter().enumerate() {
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        l,
                        vec2(x + 50.0, 360.0 + 44.0 * i as f32),
                        32.0,
                        Align::Left,
                        theme::TEXT,
                    );
                }
                return;
            }
            let view = Rect::new(x + 10.0, 290.0, w - 20.0, HEIGHT);
            // Line up the first visible song with the bottom of the pinned heading.
            // Interpolate through each extra heading as the selection moves.
            let offset = |first: f32| {
                let extra: f32 =
                    self.sections.iter().skip(1).map(|s| (first + 1.0 - s.rows.start as f32).clamp(0.0, 1.0)).sum();
                first * PITCH + extra * HEADER
            };
            // In a small library all three headings can fit on one screen.
            let most = offset(self.songs.len().saturating_sub(VISIBLE) as f32)
                .max(self.sections.last().map_or(0.0, Section::bottom) - HEIGHT);
            let scroll = offset(self.list.position() - (VISIBLE / 2) as f32).clamp(0.0, most);
            // Wheel events also reset the pointer idle timer. Don't let a
            // stationary cursor immediately select a different song.
            if wheel == 0.0 {
                let before = self.list.index;
                let y = cx.desk.pointer.y - view.y + scroll;
                let row = self.sections.iter().find_map(|s| s.hit(scroll, y));
                self.clicked |= self.list.mouse_row(cx, view, row);
                if self.list.index != before {
                    self.moved(cx);
                }
            }
            self.draw_list(cx, c, view, scroll, most);
            self.alphabet.draw(cx, c, self.list.index, view);
        });
        let how = Hang::new(-0.17, t.ease(0.08, 0.6, Ease::OutQuint));
        look::hang(cx, c, vec2(1430.0, 600.0), how, |cx, c| {
            self.draw_sleeve(cx, c);
            self.draw_details(cx, c);
        });
        if self.battle.is_some() {
            let mut hints = vec![("BATTLE", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc")];
            if cx.controller.is_none() {
                hints.extend([("A-Z", Color::WHITE, "Scroll wheel"), ("DIFFICULTY", Color::WHITE, "Left / Right")]);
            }
            return look::hints(cx, c, &hints);
        }
        draw_hints(cx, c, self.chart(cx).map(|ch| ch.0));
    }
}

/// Only the three platter buttons use the menu's colored button symbols.
fn draw_hints(cx: &mut Cx, c: &mut Canvas, difficulty: Option<Difficulty>) {
    let buttons = [("PLAY", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc"), ("DEMO", theme::BLUE, look::BLUE_KEY)];
    if cx.controller.is_none() {
        return look::hints(
            cx,
            c,
            &[
                buttons[0],
                buttons[1],
                buttons[2],
                ("SCORES", Color::WHITE, "Tab"),
                ("A-Z", Color::WHITE, "Scroll wheel"),
                ("DIFFICULTY", Color::WHITE, "Left / Right"),
            ],
        );
    }
    let y = 1057.0;
    let from = c.vertices.len();
    let mut start = 0.0;
    c.scope(|c| {
        c.translate(-634.0, 0.0);
        start = theme::hints(c, &mut cx.fonts, true, &buttons) - 634.0;
    });
    c.beneath(from, |c| {
        look::stroke(
            c,
            Rect::new(start - 60.0, y - 43.0, 1790.0 - start, 86.0),
            31.0,
            1.0,
            look::INK.fade(0.92),
            look::INK.fade(0.86),
        );
    });
    theme::label(c, &mut cx.fonts, "SCORES", vec2(1056.0, y + 11.0), 30.0, Align::Left, theme::TEXT);
    let button = Rect::centered(vec2(1229.0, y), 110.0, 30.0);
    c.rect(button, 15.0, Paint::vertical(look::CREAM, look::DUST));
    c.text(&mut cx.fonts, Face::Poster, "EUPHORIA", button.center() + vec2(0.0, 7.5), 21.0, Align::Center, look::INK);
    theme::label(c, &mut cx.fonts, "A-Z", vec2(1320.0, y + 11.0), 30.0, Align::Left, theme::TEXT);
    alphabet::knob(cx, c, vec2(1400.0, y), 0.64);
    theme::label(c, &mut cx.fonts, "DIFFICULTY", vec2(1458.0, y + 11.0), 30.0, Align::Left, theme::TEXT);
    // The little fader shows the chosen chart, independent of the physical stop.
    let x = 1642.0;
    c.rect(Rect::new(x - 6.0, y - 5.0, 84.0, 10.0), 5.0, Paint::from(look::INK).stroke(2.0, look::DUST));
    for i in 0..4 {
        let at = x + i as f32 * 24.0;
        c.rect(Rect::new(at - 1.0, y - 11.0, 2.0, 6.0), 0.0, look::DUST);
        if difficulty == Some(Difficulty::ALL[i]) {
            c.rect(Rect::centered(vec2(at, y), 18.0, 34.0), 2.0, Paint::horizontal(look::CREAM, look::DUST));
            c.rect(Rect::centered(vec2(at, y), 3.0, 28.0), 0.0, look::INK);
        }
    }
}

impl SongSelect {
    fn draw_list(&self, cx: &mut Cx, c: &mut Canvas, view: Rect, scroll: f32, most: f32) {
        let (x, w) = (view.x - 10.0, view.w + 20.0);
        c.scope(|c| {
            // Brush strokes reach past their row.
            c.clip(Rect::new(view.x - 6.0, view.y, view.w + 86.0, view.h));
            c.translate(0.0, view.y - scroll);
            for group in &self.sections {
                if group.bottom() <= scroll || group.top >= scroll + view.h {
                    continue;
                }
                let origin = group.top + HEADER - group.rows.start as f32 * PITCH;
                let shown = |i: usize| {
                    group.rows.contains(&i)
                        && (scroll - PITCH..scroll + view.h - PITCH * 0.5).contains(&(origin + i as f32 * PITCH))
                };
                let row = Rect::new(x + 14.0, origin, w - 40.0, PITCH);
                look::rows(c, cx, &self.list, row, group.rows.end, shown, |c, cx, i, r, near| {
                    let row = &self.songs[i];
                    let k = self.t.stagger(i.min(VISIBLE), 0.14, 0.04, 0.35, Ease::OutQuint);
                    c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                    let left = r.x + 26.0;
                    let title = cx.fonts.fit(Face::Bold, &row.song.file.title(), 36.0, w - 255.0);
                    theme::label(
                        c,
                        &mut cx.fonts,
                        &title,
                        vec2(left, r.y + 40.0),
                        36.0,
                        Align::Left,
                        look::PAPER.scale(0.80).mix(Color::WHITE, near),
                    );
                    let artist = cx.fonts.fit(Face::Regular, &row.song.file.artist(), 24.0, w - 255.0);
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        &artist,
                        vec2(left, r.y + 69.0),
                        24.0,
                        Align::Left,
                        rgb(0x9a8f90).mix(rgb(0xffd2f0), near),
                    );
                    let want = cx.settings.difficulty as i32;
                    let best = row
                        .charts
                        .iter()
                        .min_by_key(|c| (c.0 as i32 - want).abs())
                        .and_then(|(d, _, id)| cx.scores.best(&row.song.id, *d, *id.as_ref().ok()?));
                    for s in 0..5 {
                        let at = vec2(r.right() - 152.0 + 29.0 * s as f32, r.y + 41.0);
                        let lit = best.is_some_and(|b| b.stars > s);
                        c.star(
                            at,
                            12.0,
                            if lit {
                                look::ACID.into()
                            } else {
                                Paint::none().stroke(1.6, rgb(0x6a5f68).mix(rgb(0xe08ac8), near))
                            },
                        );
                    }
                });
                let y = group.heading(scroll);
                let bar = Rect::new(x + 18.0, y, w - 46.0, HEADER);
                let active = group.rows.contains(&self.list.index);
                c.rect(bar, 0.0, Paint::horizontal(rgb(0x302633), rgb(0x1c171f)));
                if active {
                    c.rect(Rect::new(bar.x, y + 4.0, 6.0, HEADER - 8.0), 0.0, look::PINK);
                }
                look::letters(
                    c,
                    &mut cx.fonts,
                    &group.title.to_uppercase(),
                    vec2(x + 40.0, y + 32.0),
                    30.0,
                    Align::Left,
                    if active { Color::WHITE } else { look::PAPER.scale(0.72) },
                );
                let count = group.rows.len();
                let text = if count == 1 { "1 MIX".to_string() } else { format!("{count} MIXES") };
                c.text(
                    &mut cx.fonts,
                    Face::Bold,
                    &text,
                    vec2(bar.right() - 20.0, y + 29.0),
                    21.0,
                    Align::Right,
                    look::PAPER,
                );
            }
        });
        if most > 0.0 {
            let track = Rect::new(x + w - 20.0, view.y + 6.0, 5.0, view.h - 14.0);
            let h = (track.h * view.h / (view.h + most)).max(18.0);
            c.rect(track, 2.0, rgba(0xffffff, 0.07));
            c.rect(Rect::new(track.x, track.y + (track.h - h) * scroll / most, track.w, h), 2.0, rgb(0x8a8a8a));
        }
    }

    fn draw_sleeve(&self, cx: &mut Cx, c: &mut Canvas) {
        let Some(row) = self.row() else { return };
        let k = Ease::OutBack.at(self.list.since / 0.34);
        let out = Ease::OutQuint.at((self.list.since - 0.12) / 0.5);
        let r = Rect::centered(vec2(1300.0, 330.0), 372.0, 372.0);
        let label = self.chart(cx).map_or(theme::ORANGE, |ch| theme::difficulty(ch.0));
        look::raised(c, r.center(), 40.0, |c| {
            c.rotate_at(r.center(), -0.055 - 0.25 * (1.0 - k))
                .scale_at(r.center(), 0.7 + 0.3 * k, 0.7 + 0.3 * k)
                .fade((self.list.since / 0.08).min(1.0));
            look::sleeve(c, r, Some(&row.song.id), out, cx.clock * 3.49, label);
        });
    }

    fn draw_details(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let Some(row) = self.row() else { return };
        let (x, w, top, bottom) = (1010.0, 840.0, 520.0, 1010.0);
        let arrive = self.t.ease(0.1, 0.45, Ease::OutQuint);
        let k = self.still.ease(0.0, 0.3, Ease::OutQuint);
        let f = &row.song.file;
        let mut picked = None;
        c.scope(|c| {
            c.fade(arrive);
            look::slab(c, Rect::new(x, top, w, bottom - top), rgb(0xc92a17), 23.0);

            // With two songs, a chip shows which lane each plays on.
            let two = f.tracks.len() > 1;
            let (pitch, first) = if two { (98.0, top + 16.0) } else { (98.0, top + 62.0) };
            for (i, track) in f.tracks.iter().take(2).enumerate() {
                let y = first + pitch * i as f32;
                let color = if i == 0 { theme::GREEN } else { theme::BLUE };
                c.scope(|c| {
                    c.fade(k).translate(30.0 * (1.0 - k), 0.0);
                    if two {
                        let chip = Rect::new(x + 24.0, y + 12.0, 56.0, 62.0);
                        c.rect(chip, 0.0, Paint::vertical(color.scale(0.95), color.scale(0.6)));
                        theme::label(
                            c,
                            &mut cx.fonts,
                            if i == 0 { "A" } else { "B" },
                            vec2(chip.center().x, chip.y + 45.0),
                            40.0,
                            Align::Center,
                            Color::WHITE,
                        );
                    }
                    let left = x + if two { 102.0 } else { 28.0 };
                    let room = x + w - 28.0 - left;
                    let (title, size) = theme::shrink(&mut cx.fonts, Face::Bold, &track.title, 42.0, 27.0, room);
                    let lone = track.artist.is_empty();
                    theme::label(
                        c,
                        &mut cx.fonts,
                        &title,
                        vec2(left, y + if lone { 56.0 } else { 44.0 }),
                        size,
                        Align::Left,
                        theme::TEXT,
                    );
                    let (artist, size) = theme::shrink(&mut cx.fonts, Face::Regular, &track.artist, 27.0, 21.0, room);
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        &artist,
                        vec2(left, y + 77.0),
                        size,
                        Align::Left,
                        rgb(0xa2a2a2),
                    );
                });
            }

            let strip = Rect::new(x, top + 222.0, w, 48.0);
            c.rect(strip, 0.0, Paint::vertical(rgb(0x3a2e3c), rgb(0x2a202c)).pattern(Pattern::Hatch(11.0, 0.05)));
            let mut facts = vec![format!("{:.0} BPM", f.tempo.bpm_at(f.preview)), theme::clock(f.length)];
            if row.song.on_disc() {
                facts.push(f.charter.clone());
            }
            facts.extend((!f.genre.is_empty()).then(|| f.genre.clone()));
            let facts = cx.fonts.fit(Face::Bold, &facts.join("     "), 27.0, w - 56.0);
            c.scope(|c| {
                c.fade(k);
                theme::label(
                    c,
                    &mut cx.fonts,
                    &facts,
                    vec2(x + 28.0, strip.bottom() - 14.0),
                    27.0,
                    Align::Left,
                    look::ACID,
                );
            });

            // Every difficulty has a fixed place. Missing ones leave a gap.
            let current = self.chart(cx).map(|c| c.0);
            let cell = (w - 56.0 + 10.0) / 4.0;
            for (i, d) in Difficulty::ALL.into_iter().enumerate() {
                let r = Rect::new(x + 28.0 + i as f32 * cell, strip.bottom() + 20.0, cell - 10.0, 84.0);
                let color = theme::difficulty(d);
                let Some(&(_, level, _)) = row.charts.iter().find(|c| c.0 == d) else {
                    c.rect(r, 0.0, rgba(0, 0.25));
                    c.text(
                        &mut cx.fonts,
                        Face::Bold,
                        d.name(),
                        vec2(r.x + 14.0, r.y + 37.0),
                        29.0,
                        Align::Left,
                        rgb(0x474747),
                    );
                    continue;
                };
                let on = Some(d) == current;
                let touch = cx.desk.touch(Id::new(("difficulty", i)), r);
                if touch.hover {
                    cx.desk.cursor = Cursor::Hand;
                }
                if touch.clicked {
                    picked = Some(d);
                }
                if on {
                    c.rect(r, 0.0, Paint::vertical(color.scale(0.9), color.scale(0.55)).glow(14.0, color.fade(0.30)));
                    c.rect(Rect::new(r.x, r.y, r.w, 3.0), 0.0, color.mix(Color::WHITE, 0.45));
                } else {
                    c.rect(
                        r,
                        0.0,
                        Paint::from(rgb(if touch.hover { 0x232323 } else { 0x151515 })).stroke(2.0, rgb(0x3a3a3a)),
                    );
                }
                c.text(
                    &mut cx.fonts,
                    Face::Bold,
                    d.name(),
                    vec2(r.x + 14.0, r.y + 37.0),
                    29.0,
                    Align::Left,
                    if on { Color::WHITE } else { rgb(0xa2a2a2) },
                );
                let step = (r.w - 28.0 + 4.0) / 10.0;
                for p in 0..10 {
                    let at = Rect::new(r.x + 14.0 + step * p as f32, r.y + 54.0, step - 4.0, 14.0);
                    c.rect(
                        at,
                        0.0,
                        match (p < level, on) {
                            (true, true) => Color::WHITE,
                            (true, false) => color.scale(0.75),
                            _ => rgba(0xffffff, 0.11),
                        },
                    );
                }
            }

            let y = strip.bottom() + 164.0;
            if let Some(m) = &self.message {
                for (i, l) in cx.fonts.wrap(Face::Regular, m, 26.0, w - 56.0).iter().take(2).enumerate() {
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        l,
                        vec2(x + 28.0, y - 12.0 + 34.0 * i as f32),
                        26.0,
                        Align::Left,
                        theme::RED,
                    );
                }
                return;
            }
            if let Some(setup) = &self.battle {
                // Who plays what.
                let half = (w - 56.0) / 2.0;
                for (who, p) in setup.players.iter().enumerate() {
                    let d = match (who, p.control.human()) {
                        (1, true) => nearest(&row.song, p.difficulty),
                        _ => current.unwrap_or(p.difficulty),
                    };
                    let at = vec2(x + 28.0 + half * who as f32, y - 24.0);
                    c.rect(
                        Rect::new(at.x, at.y, 8.0, 48.0),
                        0.0,
                        Paint::from(TEAMS[who]).glow(8.0, TEAMS[who].fade(0.5)),
                    );
                    let name = cx.fonts.fit(Face::Bold, &p.name, 34.0, half - 150.0);
                    let pen = at.x + 24.0;
                    let end =
                        theme::label(c, &mut cx.fonts, &name, vec2(pen, at.y + 36.0), 34.0, Align::Left, theme::TEXT);
                    let text = vec2(pen + end + 18.0, at.y + 35.0);
                    c.text(&mut cx.fonts, Face::Bold, d.name(), text, 27.0, Align::Left, theme::difficulty(d));
                }
                return;
            }
            let best =
                self.chart(cx).and_then(|(d, _, id)| cx.scores.best(&row.song.id, *d, *id.as_ref().ok()?)).cloned();
            for i in 0..5 {
                let lit = best.as_ref().is_some_and(|b| b.stars > i);
                let paint = if lit { Paint::from(theme::LIME) } else { Paint::none().stroke(2.0, rgb(0x5c5c5c)) };
                c.star(vec2(x + 48.0 + 44.0 * i as f32, y), 19.0, paint);
            }
            match best {
                Some(b) => {
                    let end = x + w - 28.0;
                    let sw = c.text(
                        &mut cx.fonts,
                        Face::Digits,
                        &b.score.to_string(),
                        vec2(end, y + 17.0),
                        46.0,
                        Align::Right,
                        theme::digits(),
                    );
                    let who = format!("{}   {:.0}%", b.player, b.percent);
                    let who = cx.fonts.fit(Face::Regular, &who, 27.0, end - sw - 24.0 - (x + 270.0));
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        &who,
                        vec2(end - sw - 24.0, y + 10.0),
                        27.0,
                        Align::Right,
                        theme::TEXT,
                    );
                }
                None => {
                    _ = c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        "No score yet",
                        vec2(x + w - 28.0, y + 10.0),
                        27.0,
                        Align::Right,
                        theme::MUTED,
                    )
                }
            }
        });
        if let Some(d) = picked.filter(|d| *d != cx.settings.difficulty) {
            self.fader_travel.fill(0.0);
            cx.settings.difficulty = d;
            cx.play_sfx(|s| &s.tick);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_controller_travel_in_song_select_changes_difficulty() {
        use Difficulty::*;
        use djc_input::{Calibration, Decoder, RawPad};
        let root = std::env::temp_dir().join(format!("djclone-difficulty-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut song = crate::capture::sampler_song(&root).unwrap();
        let chart = song.file.charts[&Hard].clone();
        song.file.charts = Difficulty::ALL.into_iter().map(|d| (d, chart.clone())).collect();
        let mut cx = Cx::new(&root, true).unwrap();
        let mut sparse = song.clone();
        sparse.file.charts.retain(|&d, _| d == Easy || d == Expert);
        cx.library.songs = vec![song, sparse];
        cx.settings.difficulty = Medium;
        let mut screen = SongSelect::new(&mut cx);
        let mut deck = Decoder::new(Source::Pad(PS3_SLOT));
        let mut time = 0.0;
        let mut slide = |s: &mut SongSelect, cx: &mut Cx, raw: i16| {
            time += 0.01;
            let cal = Calibration::default().flipped(cx.settings.input.flipped);
            deck.sample(RawPad { fader: raw, ..Default::default() }, time, &cal, |e| {
                s.input(cx, &e);
            });
            cx.settings.difficulty
        };
        // Starting at the right stop, with ordinary noise, never snaps to Expert.
        for value in [32767, 32500, 32700, 32400, 32767] {
            assert_eq!(slide(&mut screen, &mut cx, value), Medium);
        }
        assert_eq!(cx.controller, None, "no controller prompt on idle reports");
        assert_eq!(slide(&mut screen, &mut cx, 0), Easy);
        assert_eq!(cx.controller, Some(PS3_SLOT));
        assert_eq!(slide(&mut screen, &mut cx, -32768), Easy);
        for i in 1..=100 {
            slide(&mut screen, &mut cx, (-32768 + 65535 * i / 100) as i16);
        }
        assert_eq!(cx.settings.difficulty, Expert);
        assert_eq!(slide(&mut screen, &mut cx, -32768), Easy);
        assert_eq!(slide(&mut screen, &mut cx, -16000), Easy);
        screen.resume(&mut cx);
        assert_eq!(slide(&mut screen, &mut cx, -9000), Easy, "old partial travel was cleared");
        screen.jump(&mut cx, 1);
        assert_eq!(slide(&mut screen, &mut cx, 6000), Easy);
        assert_eq!(slide(&mut screen, &mut cx, 16000), Expert, "skip unavailable charts");
        screen.nav(&mut cx, Nav::Left);
        assert_eq!(cx.settings.difficulty, Easy);
        screen.input(
            &mut cx,
            &Event {
                time: 0.0,
                source: Source::Keyboard,
                kind: Kind::Fader { position: 1.0, delta: 1.0, zone: djc_core::FaderPos::Right },
            },
        );
        assert_eq!(cx.settings.difficulty, Easy);
        let mut other = Decoder::new(Source::Pad(0));
        cx.settings.input.flipped = true;
        for raw in [-32768, -9000] {
            other.sample(
                RawPad { fader: raw, ..Default::default() },
                1.0,
                &Calibration::default().flipped(true),
                |e| {
                    screen.input(&mut cx, &e);
                },
            );
        }
        assert_eq!(cx.settings.difficulty, Expert, "physical right is harder even when flipped");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn wheel_wins_over_hover_and_only_pad_effects_move_the_dial() {
        let root = std::env::temp_dir().join(format!("djclone-alphabet-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let sample = crate::capture::sampler_song(&root).unwrap();
        let mut cx = Cx::new(&root, true).unwrap();
        cx.library.songs = ["Alpha", "Another", "Echo", "Zulu"]
            .map(|title| {
                let mut song = sample.clone();
                song.file.title = title.to_owned();
                song
            })
            .into();
        let mut screen = SongSelect::new(&mut cx);
        let mut canvas = Canvas::new(vec2(1920.0, 1200.0));
        screen.update(&mut cx, 1.0);
        cx.desk.moved(vec2(450.0, 370.0));
        cx.controller = Some(0);
        cx.desk.wheel(-1.0);
        screen.draw(&mut cx, &mut canvas);
        assert_eq!(cx.controller, None);
        assert_eq!(screen.list.index, 2, "skip the second A even with the mouse on the first A");
        cx.desk.end_frame(0.01);

        let event = |source, kind| Event { source, kind, time: 0.0 };
        for value in [0.0, 0.1] {
            screen.input(&mut cx, &event(Source::Keyboard, Kind::Effects(value)));
        }
        assert_eq!(screen.list.index, 2);
        screen.input(&mut cx, &event(Source::Pad(0), Kind::Effects(0.5)));
        screen.input(&mut cx, &event(Source::Pad(PS3_SLOT), Kind::Effects(-0.2)));
        assert_eq!(screen.list.index, 2);
        screen.input(&mut cx, &event(Source::Pad(0), Kind::Effects(0.6)));
        assert_eq!(screen.list.index, 3);
        assert_eq!(cx.controller, Some(0));
        screen.input(&mut cx, &event(Source::Pad(0), Kind::Connected(false)));
        screen.input(&mut cx, &event(Source::Pad(0), Kind::Effects(-0.8)));
        assert_eq!(screen.list.index, 3);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dividers_stay_out_of_the_song_indices_and_pointer_hits() {
        let groups = sections(["User songs", "User songs", "DJ Hero", "DJ Hero 2"].into_iter());
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].rows, 0..2);
        let hit = |scroll, y| groups.iter().find_map(|g| g.hit(scroll, scroll + y));
        assert_eq!(hit(0.0, HEADER), Some(0));
        assert_eq!(hit(0.0, HEADER + PITCH), Some(1));
        assert_eq!(hit(0.0, groups[1].top), None);
        assert_eq!(hit(0.0, groups[1].top + HEADER), Some(2));
        assert_eq!(hit(PITCH, HEADER - 1.0), None);
        assert_eq!(hit(PITCH, HEADER), Some(1));
        assert_eq!(hit(groups[2].top, HEADER), Some(3));
        assert_eq!(sections(["DJ Hero 2"].into_iter())[0].top, 0.0);
    }
}
