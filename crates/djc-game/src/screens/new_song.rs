//! "New...": pick the one or two recordings of a mix. Title and artist come from tags or file names.

use super::AUDIO;
use super::editor::Editor;
use super::work::{SongWork, Step, go_on};
use crate::app::{Cx, Go, Screen};
use crate::street::Spot;
use crate::widgets::{Look, Number, button, caption, card, field, number, paragraph, text};
use crate::{look, theme};
use djc_analysis::Heard;
use djc_core::TempoChange;
use djc_edit::{Document, NewSource, Timed};
use djc_platform::FilePicker;
use djc_ui::{Canvas, Face, Key, Mods, Paint, Rect, rgb, vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

const H: f32 = 54.0;

enum Hearing {
    /// Progress in thousandths.
    Going(Receiver<anyhow::Result<Heard>>, Arc<AtomicU32>),
    Done(Heard),
    Failed(String),
}

struct Slot {
    path: PathBuf,
    title: String,
    artist: String,
    hearing: Hearing,
    timed: Timed,
    unsure: Vec<(f64, f64)>,
    /// Beat tracking and stem separation. These take longer; editing can start before they finish.
    work: SongWork,
}

impl Slot {
    fn new(path: PathBuf) -> Self {
        let tags = djc_audio::tags(&path);
        let title = if tags.title.is_empty() { name_from(&path) } else { tags.title };
        let (tx, rx) = std::sync::mpsc::channel();
        let progress = Arc::new(AtomicU32::new(0));
        let (p, file) = (progress.clone(), path.clone());
        std::thread::spawn(move || {
            _ = tx.send(djc_analysis::listen(&file, &|k| p.store((k * 1000.0) as u32, Ordering::Relaxed)))
        });
        let work = SongWork::new(path.clone());
        Self {
            path,
            title,
            artist: tags.artist,
            hearing: Hearing::Going(rx, progress),
            timed: Timed::Guess,
            unsure: vec![],
            work,
        }
    }

    fn poll(&mut self, offline: bool) {
        if let Hearing::Going(rx, _) = &self.hearing {
            self.hearing = match rx.try_recv() {
                Ok(Ok(h)) => Hearing::Done(h),
                Ok(Err(e)) => Hearing::Failed(format!("{e:#}")),
                Err(TryRecvError::Disconnected) => Hearing::Failed("This file could not be read.".into()),
                Err(TryRecvError::Empty) => return,
            };
        }
        // Finished stems are cached on disk, the editor picks them up there.
        let news = self.work.poll(offline);
        if let (Some(t), Hearing::Done(h), Timed::Guess) = (news.timing, &mut self.hearing, self.timed) {
            (h.tempo, h.sure, self.timed, self.unsure) = (t.tempo, true, Timed::Tool, t.unsure);
        }
    }

    fn source(&self) -> Option<NewSource> {
        let Hearing::Done(h) = &self.hearing else { return None };
        Some(NewSource {
            audio: self.path.clone(),
            title: self.title.trim().into(),
            artist: self.artist.trim().into(),
            tempo: h.tempo.clone(),
            length: h.length,
            timed: self.timed,
            unsure: self.unsure.clone(),
        })
    }
}

/// Title for a file without tags.
fn name_from(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    stem.replace('_', " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub struct NewSong {
    slots: [Option<Slot>; 2],
    charter: String,
    picking: Option<(usize, FilePicker)>,
    message: Option<String>,
    go: Go,
}

impl NewSong {
    pub fn new(cx: &mut Cx) -> Self {
        cx.audio.stop(0.3);
        Self {
            slots: [None, None],
            // "PLAYER" is the default, so no name was entered yet.
            charter: if cx.settings.player == "PLAYER" { String::new() } else { cx.settings.player.clone() },
            picking: None,
            message: None,
            go: Go::Stay,
        }
    }

    /// For captures.
    pub fn with(mut self, slot: usize, path: &Path) -> Self {
        self.slots[slot] = Some(Slot::new(path.into()));
        self
    }

    fn ready(&self) -> bool {
        self.slots[0].is_some() && self.slots.iter().flatten().all(|s| s.source().is_some())
    }

    fn create(&mut self, cx: &mut Cx) {
        let sources = self.slots.iter().flatten().filter_map(Slot::source).collect();
        match Document::create(
            &cx.root.join("songs"),
            djc_edit::NewSong { sources, charter: self.charter.trim().into() },
        ) {
            Ok(doc) => {
                cx.play_sfx(|s| &s.confirm);
                let work = self.slots.iter_mut().filter_map(Option::take).map(|s| s.work).collect();
                self.go = Go::Replace(Box::new(Editor::with_work(cx, doc, work)));
            }
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    fn draw_slot(&mut self, cx: &mut Cx, c: &mut Canvas, i: usize, r: Rect) {
        card(c, cx, r, 30.0, ["Song A", "Song B (optional)"][i], [theme::GREEN, theme::BLUE][i]);
        let (x, w) = (r.x + 30.0, r.w - 60.0);
        let Some(slot) = &mut self.slots[i] else {
            let drop = Rect::new(x, r.y + 90.0, w, r.h - 130.0);
            c.rect(drop, 6.0, Paint::from(rgb(0x120d14)).stroke(2.0, look::LINE));
            if button(
                c,
                cx,
                ("choose", i),
                Rect::new(drop.center().x - 150.0, drop.center().y - 50.0, 300.0, 64.0),
                "CHOOSE A FILE",
                if i == 0 { Look::Main } else { Look::Plain },
            ) && self.picking.is_none()
            {
                self.picking = Some((i, FilePicker::open(cx.window, ["Choose song A", "Choose song B"][i], &AUDIO)));
            }
            let hint = "or drop one on this window";
            let hw = cx.fonts.width(djc_ui::Face::Regular, hint, 26.0);
            text(c, cx, drop.center().x - hw / 2.0, drop.center().y + 58.0, 26.0, look::DUST, hint);
            return;
        };
        let file = slot.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = cx.fonts.fit(djc_ui::Face::Regular, &file, 25.0, w - 180.0);
        text(c, cx, x, r.y + 104.0, 25.0, look::ACID, &file);
        let remove =
            button(c, cx, ("remove", i), Rect::new(r.right() - 180.0, r.y + 74.0, 150.0, 46.0), "REMOVE", Look::Plain);
        caption(c, cx, x, r.y + 176.0, "Title");
        field(c, cx, ("title", i), Rect::new(x, r.y + 176.0, w, H), &mut slot.title, "");
        caption(c, cx, x, r.y + 270.0, "Artist");
        field(c, cx, ("artist", i), Rect::new(x, r.y + 270.0, w, H), &mut slot.artist, "");
        let y = r.y + 368.0;
        match &mut slot.hearing {
            Hearing::Going(_, progress) => {
                let k = progress.load(Ordering::Relaxed) as f32 / 1000.0;
                caption(c, cx, x, y, "Listening for the beat…");
                c.rect(Rect::new(x, y + 14.0, w, 14.0), 3.0, look::WELL);
                c.rect(Rect::new(x, y + 14.0, w * k.clamp(0.02, 1.0), 14.0), 3.0, look::PINK);
            }
            Hearing::Done(h) => {
                let many = h.tempo.changes.len() > 1;
                let half = (w - 20.0) / 2.0;
                let mut bpm = h.tempo.changes[0].bpm;
                caption(c, cx, x, y, "Tempo");
                if number(
                    c,
                    cx,
                    ("bpm", i),
                    Rect::new(x, y, half, H),
                    &mut bpm,
                    &Number { range: 20.0..=400.0, step: 1.0, decimals: 3, unit: "BPM" },
                ) {
                    h.tempo.changes = vec![TempoChange { tick: 0, bpm }];
                    slot.timed = Timed::Hand;
                }
                let mut offset = h.tempo.offset * 1000.0;
                caption(c, cx, x + half + 20.0, y, "First beat at");
                if number(
                    c,
                    cx,
                    ("offset", i),
                    Rect::new(x + half + 20.0, y, half, H),
                    &mut offset,
                    &Number { range: 0.0..=600_000.0, step: 10.0, decimals: 0, unit: "ms" },
                ) {
                    h.tempo.offset = offset / 1000.0;
                    slot.timed = Timed::Hand;
                }
                let (words, color) = match (&slot.work.timing, slot.timed) {
                    (_, Timed::Hand) => (String::new(), look::DUST),
                    (_, Timed::Tool) if many => {
                        ("The beat was found. The tempo changes along the song.".into(), look::DUST)
                    }
                    (_, Timed::Tool) => ("The beat was found.".into(), look::DUST),
                    (Step::Running(job), _) if job.part() > 0.0 => {
                        (format!("A first guess. {} {:.0} %.", job.stage(), job.part() * 100.0), look::CREAM)
                    }
                    (Step::Running(job), _) => (format!("A first guess. {}.", job.stage()), look::CREAM),
                    (Step::Failed(why), _) => {
                        let why = cx.fonts.fit(Face::Regular, why, 24.0, w);
                        (format!("Only a guess, because the timing tool failed: {why}"), look::ACID)
                    }
                    _ if h.sure => ("Found a steady beat.".into(), look::DUST),
                    _ => ("No steady beat was found. Check the tempo in the editor.".into(), look::ACID),
                };
                paragraph(
                    c,
                    cx,
                    x,
                    y + 92.0,
                    w,
                    24.0,
                    color,
                    format!("{}   {words}", theme::clock(h.length)).trim_end(),
                );
            }
            Hearing::Failed(why) => {
                let why = cx.fonts.fit(Face::Regular, why, 25.0, w * 2.5);
                _ = paragraph(c, cx, x, y + 10.0, w, 25.0, theme::RED, &why)
            }
        }
        if remove {
            self.slots[i] = None;
        }
    }
}

impl Screen for NewSong {
    fn quiet(&self) -> bool {
        true
    }

    fn raw(&self) -> bool {
        true
    }
    fn desktop(&self) -> bool {
        true
    }

    fn update(&mut self, cx: &mut Cx, _dt: f32) -> Go {
        if let Some((slot, picker)) = &mut self.picking
            && let Some(answer) = picker.poll()
        {
            if let Some(path) = answer {
                self.slots[*slot] = Some(Slot::new(path));
                self.message = None;
            }
            self.picking = None;
        }
        self.slots.iter_mut().flatten().for_each(|s| s.poll(cx.offline));
        // Only once the file is known to be readable audio.
        let mut heard: Vec<&mut SongWork> = self
            .slots
            .iter_mut()
            .flatten()
            .filter(|s| matches!(s.hearing, Hearing::Done(_)))
            .map(|s| &mut s.work)
            .collect();
        go_on(&mut heard, &cx.root, cx.offline);
        if cx.offline && self.slots.iter().flatten().any(|s| matches!(s.hearing, Hearing::Going(..))) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::mem::replace(&mut self.go, Go::Stay)
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        for path in cx.desk.take_dropped() {
            // First free slot. If both are taken, song B is replaced.
            let slot = self.slots.iter().position(Option::is_none).unwrap_or(1);
            self.slots[slot] = Some(Slot::new(path));
            self.message = None;
        }
        look::dusk(cx, c, Spot::Edit, 0.7);
        look::banner(c, &mut cx.fonts, "NEW MIX", vec2(110.0, 146.0), 1.0, rgb(0xe07a10));
        for i in 0..2 {
            self.draw_slot(cx, c, i, Rect::new(80.0 + 890.0 * i as f32, 200.0, 870.0, 530.0));
        }
        c.rect(Rect::new(80.0, 756.0, 540.0, 118.0), 2.0, look::sheet().stroke(2.0, look::LINE));
        caption(c, cx, 100.0, 800.0, "Mapped by");
        field(c, cx, "charter", Rect::new(100.0, 800.0, 500.0, H), &mut self.charter, "");
        if let Some(m) = &self.message {
            c.rect(Rect::new(80.0, 890.0, 1140.0, 110.0), 2.0, look::sheet().stroke(2.0, theme::RED));
            paragraph(c, cx, 100.0, 930.0, 1100.0, 26.0, look::CREAM, m);
        }
        let ready = self.ready();
        if button(
            c,
            cx,
            "create",
            Rect::new(1500.0, 1010.0, 340.0, 76.0),
            "START EDITING",
            if ready { Look::Main } else { Look::Off },
        ) {
            self.create(cx);
        }
        if button(c, cx, "back", Rect::new(1270.0, 1010.0, 210.0, 76.0), "BACK", Look::Plain)
            || cx.desk.take(Key::Escape, Mods::NONE)
        {
            cx.play_sfx(|s| &s.back);
            self.go = Go::Pop;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_come_from_file_names() {
        assert_eq!(super::name_from(std::path::Path::new("a/SUMMER_TRIANGLE.mp3")), "SUMMER TRIANGLE");
        assert_eq!(super::name_from(std::path::Path::new("パステルハウス.mp3")), "パステルハウス");
    }
}
