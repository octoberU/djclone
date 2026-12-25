use super::{List, Mode, Play, Scores};
use crate::app::{Cx, Go, Loading, Nav, Screen, load_music};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use djc_core::Difficulty;
use djc_song::Song;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Cursor, Face, Id, Paint, Pattern, Rect, rgb, rgba, vec2};
use std::sync::Arc;

/// Seconds before a preview loads, so scrolling stays cheap.
const SETTLE: f32 = 0.35;
const VISIBLE: usize = 8;
const PITCH: f32 = 88.0;

struct Row {
    song: Song,
    /// Difficulty, level, and the chart fingerprint or why it cannot be read.
    charts: Vec<(Difficulty, u8, Result<u64, String>)>,
}

pub struct SongSelect {
    songs: Vec<Row>,
    list: List,
    t: Timeline,
    still: Timeline,
    preview: Option<Loading>,
    playing: Option<usize>,
    message: Option<String>,
    clicked: bool,
    /// A preview has played, so keep the menu music off between songs.
    heard: bool,
}

fn unreadable(errors: &[djc_song::SongError]) -> Option<String> {
    let first = errors.first()?;
    Some(match errors.len() {
        1 => format!("A song could not be read. {first}"),
        n => format!("{n} songs could not be read. {first}"),
    })
}

impl SongSelect {
    pub fn new(cx: &mut Cx) -> Self {
        if !cx.offline {
            // Songs may have been added since the start.
            cx.library = djc_song::Library::scan(&cx.root.join("songs"));
        }
        let songs: Vec<Row> = cx
            .library
            .songs
            .iter()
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
        Self {
            list: List::new(songs.len()),
            songs,
            t: Timeline::default(),
            still: Timeline::default(),
            preview: None,
            playing: None,
            message: unreadable(&cx.library.errors),
            clicked: false,
            heard: false,
        }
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
        let i = charts.iter().position(|c| c.0 == now).unwrap_or(0) as isize + step;
        if let Some(c) = usize::try_from(i).ok().and_then(|i| charts.get(i)) {
            cx.settings.difficulty = c.0;
            cx.play_sfx(|s| &s.tick);
        }
    }

    fn play(&mut self, cx: &mut Cx, mode: Mode) -> Go {
        let (Some(row), Some(d)) = (self.row(), self.chart(cx).map(|c| c.0)) else { return Go::Stay };
        match Play::new(cx, &row.song, d, mode) {
            Ok(p) => {
                cx.save_settings();
                self.preview = None;
                self.playing = None;
                Go::Push(Box::new(p))
            }
            Err(e) => {
                self.message = Some(e.to_string());
                Go::Stay
            }
        }
    }

    /// After the selection changed.
    fn moved(&mut self, cx: &mut Cx) {
        self.still.restart();
        self.message = None;
        // A preview still loading is dropped with its receiver.
        self.preview = None;
        if self.playing.take().is_some() {
            cx.audio.stop(0.25);
        }
    }

    fn update_preview(&mut self, cx: &mut Cx) {
        if self.playing == Some(self.list.index) || self.still.t < SETTLE || cx.offline {
            return;
        }
        let Some(row) = self.row() else { return };
        match &self.preview {
            None => self.preview = Some(load_music(&row.song, cx.audio.sample_rate())),
            Some(rx) => match rx.try_recv() {
                Ok(Ok(music)) => {
                    let at = row.song.file.preview;
                    cx.audio.play(Arc::new(music), at, 0.8);
                    cx.audio.effect(None);
                    cx.audio.stem_gains([1.0; 4]);
                    self.playing = Some(self.list.index);
                    self.heard = true;
                    self.preview = None;
                }
                Ok(Err(e)) => {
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

    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.list.nav(cx, nav) {
            self.moved(cx);
        }
        match nav {
            Nav::Left => self.change_difficulty(cx, -1),
            Nav::Right => self.change_difficulty(cx, 1),
            Nav::Confirm | Nav::Start => return self.play(cx, Mode::Player),
            Nav::Alt => return self.play(cx, Mode::Demo),
            Nav::Select | Nav::Euphoria => {
                if let (Some(row), Some((d, _, Ok(id)))) = (self.row(), self.chart(cx)) {
                    let screen = Scores::new(row.song.clone(), *d, *id);
                    cx.play_sfx(|s| &s.confirm);
                    return Go::Push(Box::new(screen));
                }
            }
            Nav::Back => {
                cx.audio.stop(0.4);
                cx.save_settings();
                return super::pop(cx);
            }
            _ => {}
        }
        Go::Stay
    }

    fn resume(&mut self, _cx: &mut Cx) {
        self.t.restart();
        self.still.restart();
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.still.tick(dt);
        self.list.tick(dt);
        self.update_preview(cx);
        if std::mem::take(&mut self.clicked) { self.play(cx, Mode::Player) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let (x, w) = (120.0, 820.0);
        if let Some(ch) = self.chart(cx) {
            cx.street.label = theme::difficulty(ch.0);
        }
        if let (Some(row), true) = (self.row(), self.playing == Some(self.list.index) && cx.audio.clock().running()) {
            cx.street.hear(row.song.file.tempo.beat(cx.audio.clock().at(djc_platform::host_time())));
        }
        look::board(cx, c, Spot::Songs, (x, w), "PICK A MIX", 0.15, &t, |cx, c| {
            if self.songs.is_empty() {
                let help = "Put songs into the \"songs\" folder, zipped or as folders, or make one with Edit in the main menu.";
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
            let before = self.list.index;
            self.clicked |= self.list.mouse(
                cx,
                Rect::new(x + 10.0, 290.0, w - 20.0, PITCH * VISIBLE as f32),
                296.0 - self.list.scroll(VISIBLE) * PITCH,
                PITCH,
            );
            if self.list.index != before {
                self.moved(cx);
            }
            self.draw_list(cx, c, x, w);
        });
        let how = Hang::new(-0.17, t.ease(0.08, 0.6, Ease::OutQuint));
        look::hang(cx, c, vec2(1430.0, 600.0), how, |cx, c| {
            self.draw_sleeve(cx, c);
            self.draw_details(cx, c);
        });
        look::hints(
            cx,
            c,
            &[
                ("PLAY", theme::GREEN, "Enter"),
                ("BACK", theme::RED, "Esc"),
                ("DEMO", theme::BLUE, "D"),
                ("SCORES", rgb(0x5a7cff), "Tab"),
            ],
        );
    }
}

impl SongSelect {
    fn draw_list(&self, cx: &mut Cx, c: &mut Canvas, x: f32, w: f32) {
        let top = 296.0;
        let view = Rect::new(x + 10.0, top - 6.0, w - 20.0, PITCH * VISIBLE as f32 + 8.0);
        let most = (self.songs.len() as f32 - VISIBLE as f32).max(0.0);
        let scroll = self.list.scroll(VISIBLE);
        c.scope(|c| {
            // Brush strokes reach past their row.
            c.clip(Rect::new(view.x - 60.0, view.y, view.w + 140.0, view.h));
            c.translate(0.0, top - scroll * PITCH);
            let shown = |i: usize| (scroll - 1.0..=scroll + VISIBLE as f32).contains(&(i as f32));
            let row = Rect::new(x + 14.0, 0.0, w - 40.0, PITCH);
            look::rows(c, cx, &self.list, row, self.songs.len(), shown, |c, cx, i, r, near| {
                let row = &self.songs[i];
                let k = self.t.stagger(i.min(VISIBLE), 0.14, 0.04, 0.35, Ease::OutQuint);
                c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                let left = r.x + 26.0;
                let title = cx.fonts.fit(Face::Bold, &row.song.file.title(), 36.0, w - 230.0);
                theme::label(
                    c,
                    &mut cx.fonts,
                    &title,
                    vec2(left, r.y + 40.0),
                    36.0,
                    Align::Left,
                    look::PAPER.scale(0.80).mix(Color::WHITE, near),
                );
                let artist = cx.fonts.fit(Face::Regular, &row.song.file.artist(), 24.0, w - 230.0);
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
        });
        if most > 0.0 {
            let track = Rect::new(x + w - 20.0, top, 5.0, view.h - 14.0);
            let h = track.h * VISIBLE as f32 / self.songs.len() as f32;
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
            cx.settings.difficulty = d;
            cx.play_sfx(|s| &s.tick);
        }
    }
}
