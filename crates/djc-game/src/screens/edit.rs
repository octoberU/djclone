//! The list of songs and unfinished projects to edit.

use super::editor::Editor;
use super::{List, NewSong};
use crate::app::{Cx, Go, Nav, Screen};
use crate::look::{self, Hang};
use crate::street::Spot;
use crate::theme;
use crate::widgets::{Look, button, dialog};
use djc_edit::Entry;
use djc_platform::Recycling;
use djc_ui::anim::{Ease, Timeline};
use djc_ui::{Align, Canvas, Color, Face, Key, Mods, Rect, rgb, vec2};

const VISIBLE: usize = 8;
const PITCH: f32 = 88.0;
const TOP: f32 = 296.0;

pub struct EditList {
    entries: Vec<Entry>,
    list: List,
    t: Timeline,
    message: Option<(String, Color)>,
    clicked: bool,
    /// Entry in the delete question.
    asking: Option<Entry>,
    deleting: Option<(Entry, Recycling)>,
}

impl EditList {
    pub fn new(cx: &Cx) -> Self {
        let entries = djc_edit::list(&cx.root.join("songs"));
        Self {
            list: List::new(entries.len() + 1),
            entries,
            t: Timeline::default(),
            message: None,
            clicked: false,
            asking: None,
            deleting: None,
        }
    }

    /// `None` on "New...".
    fn entry(&self) -> Option<&Entry> {
        self.entries.get(self.list.index.checked_sub(1)?)
    }

    fn open(&mut self, cx: &mut Cx) -> Go {
        if self.deleting.is_some() {
            return Go::Stay;
        }
        let Some(entry) = self.entry() else {
            cx.play_sfx(|s| &s.confirm);
            return Go::Push(Box::new(NewSong::new(cx)));
        };
        match entry.open(&cx.root.join("songs")) {
            Ok(doc) => {
                cx.play_sfx(|s| &s.confirm);
                Go::Push(Box::new(Editor::new(cx, doc)))
            }
            Err(e) => {
                self.message = Some((e.to_string(), theme::RED));
                Go::Stay
            }
        }
    }

    fn ask(&mut self, cx: &mut Cx) {
        if self.deleting.is_none() && self.entry().is_some() {
            self.asking = self.entry().cloned();
            cx.play_sfx(|s| &s.tick);
        }
    }

    fn delete(&mut self, cx: &mut Cx) {
        let Some(entry) = self.asking.take() else { return };
        cx.play_sfx(|s| &s.back);
        // For a song in a zip, the whole zip.
        let what = entry.zip().unwrap_or(&entry.dir).to_path_buf();
        if cx.offline {
            // Tests must not use the real Recycle Bin.
            let bin = cx.root.join("deleted");
            let moved = std::fs::create_dir_all(&bin).and_then(|_| std::fs::rename(&what, bin.join(&entry.id)));
            self.deleted(cx, &entry, moved.map_err(|e| e.to_string()));
        } else {
            self.deleting = Some((entry.clone(), Recycling::start(what)));
        }
    }

    fn deleted(&mut self, cx: &mut Cx, entry: &Entry, done: Result<(), String>) {
        let songs = cx.root.join("songs");
        self.entries = djc_edit::list(&songs);
        self.list.len = self.entries.len() + 1;
        self.list.index = self.list.index.min(self.entries.len());
        cx.library = djc_song::Library::for_game(&songs);
        self.message = Some(match done {
            Ok(()) => (format!("\u{201c}{}\u{201d} is in the Recycle Bin.", entry.title), theme::LIME),
            Err(e) => (format!("\u{201c}{}\u{201d} could not be deleted: {e}", entry.title), theme::RED),
        });
    }

    /// Blank for a new song.
    fn draw_sleeve(&self, cx: &mut Cx, c: &mut Canvas) {
        let k = Ease::OutBack.at(self.list.since / 0.34);
        let r = Rect::centered(vec2(1400.0, 400.0), 430.0, 430.0);
        look::raised(c, r.center(), 40.0, |c| {
            c.rotate_at(r.center(), 0.05 + 0.25 * (1.0 - k))
                .scale_at(r.center(), 0.7 + 0.3 * k, 0.7 + 0.3 * k)
                .fade((self.list.since / 0.08).min(1.0));
            look::sleeve(c, r, self.entry().map(|e| e.id.as_str()), 0.85, cx.clock * 3.49, look::ACID.scale(0.9));
        });
    }

    fn draw_details(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let (x, w) = (1170.0, 620.0);
        let (mut lines, mut color) = (vec![], theme::MUTED);
        let title = self.entry().map(|e| {
            lines.push(e.artist.clone());
            if e.problem.is_none() {
                lines.push(format!("{:.0} BPM    {}", e.bpm, theme::clock(e.length)));
            }
            if let Some(p) = &e.problem {
                color = theme::RED;
                lines.push(p.clone());
            } else if !e.playable {
                lines.push("Draft: not in the Play list yet.".into());
            } else if let Some(name) = e.zip().and_then(|z| z.file_name()) {
                lines.push(format!("In {}. It is unpacked when you edit it.", name.to_string_lossy()));
            }
            e.title.clone()
        });
        if let Some((words, tone)) = &self.message {
            color = *tone;
            lines = vec![words.clone()];
        } else if let Some((e, _)) = &self.deleting {
            lines = vec![format!("Moving \u{201c}{}\u{201d} to the Recycle Bin...", e.title)];
        }
        let mut y = 734.0;
        if let Some(title) = title {
            let (title, size) = theme::shrink(&mut cx.fonts, Face::Bold, &title, 44.0, 28.0, w);
            theme::label(c, &mut cx.fonts, &title, vec2(x, y), size, Align::Left, theme::TEXT);
            y += 52.0;
        }
        // Five fit above the button.
        for l in lines.iter().flat_map(|l| cx.fonts.wrap(Face::Regular, l, 28.0, w)).take(5).collect::<Vec<_>>() {
            c.text(&mut cx.fonts, Face::Regular, &l, vec2(x, y), 28.0, Align::Left, color);
            y += 38.0;
        }
        if self.entry().is_some()
            && button(
                c,
                cx,
                "delete",
                Rect::new(x, 945.0, 200.0, 52.0),
                "DELETE...",
                if self.deleting.is_some() { Look::Off } else { Look::Plain },
            )
        {
            self.ask(cx);
        }
    }
}

impl Screen for EditList {
    fn nav(&mut self, cx: &mut Cx, nav: Nav) -> Go {
        if self.asking.is_some() {
            match nav {
                Nav::Confirm => self.delete(cx),
                Nav::Back => {
                    self.asking = None;
                    cx.play_sfx(|s| &s.back);
                }
                _ => {}
            }
            return Go::Stay;
        }
        if self.list.nav(cx, nav) {
            self.message = None;
        }
        match nav {
            Nav::Confirm | Nav::Start => self.open(cx),
            Nav::Alt => {
                self.ask(cx);
                Go::Stay
            }
            Nav::Back => super::pop(cx),
            _ => Go::Stay,
        }
    }

    /// Names and drafts may have changed in the editor.
    fn resume(&mut self, cx: &mut Cx) {
        let index = self.list.index;
        let deleting = self.deleting.take();
        *self = Self::new(cx);
        self.list.index = index.min(self.entries.len());
        self.deleting = deleting;
    }

    fn update(&mut self, cx: &mut Cx, dt: f32) -> Go {
        self.t.tick(dt);
        self.list.tick(dt);
        if let Some(done) = self.deleting.as_ref().and_then(|(_, work)| work.poll()) {
            let (entry, _) = self.deleting.take().expect("just looked");
            self.deleted(cx, &entry, done);
        }
        if std::mem::take(&mut self.clicked) { self.open(cx) } else { Go::Stay }
    }

    fn draw(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let t = self.t;
        let (x, w) = (120.0, 820.0);
        // Block the controls behind the question.
        cx.desk.blocked = self.asking.is_some();
        look::board(cx, c, Spot::Edit, (x, w), "EDIT A MIX", 0.15, &t, |cx, c| {
            let rows = self.entries.len() + 1;
            let scroll = self.list.scroll(VISIBLE);
            let view = Rect::new(x + 10.0, TOP - 6.0, w - 20.0, PITCH * VISIBLE as f32 + 8.0);
            self.clicked |= self.list.mouse(cx, view, TOP - scroll * PITCH, PITCH);
            c.scope(|c| {
                // Brush strokes reach past their row.
                c.clip(Rect::new(view.x - 60.0, view.y, view.w + 140.0, view.h));
                c.translate(0.0, TOP - scroll * PITCH);
                let shown = |i: usize| (scroll - 1.0..=scroll + VISIBLE as f32).contains(&(i as f32));
                look::rows(
                    c,
                    cx,
                    &self.list,
                    Rect::new(x + 14.0, 0.0, w - 40.0, PITCH),
                    rows,
                    shown,
                    |c, cx, i, r, near| {
                        let k = t.stagger(i.min(VISIBLE), 0.14, 0.04, 0.35, Ease::OutQuint);
                        c.fade(k).translate(-50.0 * (1.0 - k), 0.0);
                        let left = r.x + 26.0;
                        let Some(e) = i.checked_sub(1).map(|i| &self.entries[i]) else {
                            look::letters(
                                c,
                                &mut cx.fonts,
                                "NEW...",
                                vec2(left, r.y + 59.0),
                                50.0,
                                Align::Left,
                                look::ACID.mix(Color::WHITE, near),
                            );
                            return;
                        };
                        let draft = !e.playable;
                        let room = w - if draft { 230.0 } else { 100.0 };
                        let title = cx.fonts.fit(Face::Bold, &e.title, 36.0, room);
                        theme::label(
                            c,
                            &mut cx.fonts,
                            &title,
                            vec2(left, r.y + 40.0),
                            36.0,
                            Align::Left,
                            look::PAPER.scale(0.80).mix(Color::WHITE, near),
                        );
                        let artist = cx.fonts.fit(Face::Regular, &e.artist, 24.0, room);
                        c.text(
                            &mut cx.fonts,
                            Face::Regular,
                            &artist,
                            vec2(left, r.y + 69.0),
                            24.0,
                            Align::Left,
                            rgb(0x9a8f90).mix(rgb(0xffd2f0), near),
                        );
                        if draft {
                            theme::tag(
                                c,
                                &mut cx.fonts,
                                if e.problem.is_some() { "Broken" } else { "Draft" },
                                vec2(r.right() - 120.0, r.y + 26.0),
                                24.0,
                            );
                        }
                    },
                );
            });
        });
        look::hang(cx, c, vec2(1430.0, 600.0), Hang::new(-0.17, t.ease(0.08, 0.6, Ease::OutQuint)), |cx, c| {
            self.draw_sleeve(cx, c);
            if self.entry().is_none() && self.message.is_none() && self.deleting.is_none() {
                return;
            }
            look::slab(c, Rect::new(1130.0, 660.0, 700.0, 366.0), rgb(0xe07a10), 23.0);
            self.draw_details(cx, c);
        });
        look::hints(
            cx,
            c,
            &[("EDIT", theme::GREEN, "Enter"), ("BACK", theme::RED, "Esc"), ("DELETE", theme::BLUE, "Del")],
        );
        if self.asking.is_none() && cx.desk.take(Key::Delete, Mods::NONE) {
            self.ask(cx);
        }
        cx.desk.blocked = false;
        if let Some(e) = &self.asking {
            // Enter and Esc arrive as menu actions already. Drop the key presses, or they would answer twice.
            _ = (cx.desk.take(Key::Enter, Mods::NONE), cx.desk.take(Key::Escape, Mods::NONE));
            // The zip may contain other songs too.
            let what = e
                .zip()
                .and_then(|z| z.file_name())
                .map_or_else(|| e.title.clone(), |n| n.to_string_lossy().into_owned());
            let words =
                format!("\u{201c}{}\u{201d} goes to the Recycle Bin.", cx.fonts.fit(Face::Regular, &what, 28.0, 640.0));
            match dialog(c, cx, "Delete this song?", &words, &["DELETE", "KEEP"]) {
                Some(0) => self.delete(cx),
                Some(_) => self.asking = None,
                None => {}
            }
        }
    }
}
