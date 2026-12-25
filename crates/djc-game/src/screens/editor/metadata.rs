//! Metadata tab: credits, level, preview, and the tempo of songs without a mix.

use super::Editor;
use super::transport::stamp;
use crate::app::Cx;
use crate::street::Spot;
use crate::widgets::{Look, Number, button, caption, card, field, number, text};
use crate::{look, theme};
use djc_edit::Project;
use djc_song::Track;
use djc_ui::{Align, Canvas, Face, Rect, rgb, vec2};

const H: f32 = 50.0;
const ROW: f32 = 88.0;

/// A text field and the project string it edits.
struct Entry {
    name: &'static str,
    hint: &'static str,
    of: fn(&mut Project, usize) -> Option<&mut String>,
}

const TRACK: [Entry; 4] = [
    Entry { name: "Title", hint: "", of: |p, i| p.song.tracks.get_mut(i).map(|t| &mut t.title) },
    Entry { name: "Artist", hint: "", of: |p, i| p.song.tracks.get_mut(i).map(|t| &mut t.artist) },
    Entry { name: "Link", hint: "Optional", of: |p, i| p.song.tracks.get_mut(i).map(|t| &mut t.source) },
    Entry { name: "License", hint: "Optional", of: |p, i| p.song.tracks.get_mut(i).map(|t| &mut t.license) },
];
const MIX_NAME: Entry =
    Entry { name: "Mix title", hint: "Leave empty for \"first vs second\"", of: |p, _| Some(&mut p.song.title) };
const CHARTER: Entry = Entry { name: "Mapped by", hint: "", of: |p, _| Some(&mut p.song.charter) };
const GENRE: Entry = Entry { name: "Genre", hint: "Optional", of: |p, _| Some(&mut p.song.genre) };

impl Editor {
    fn entry(&mut self, cx: &mut Cx, c: &mut Canvas, e: &Entry, index: usize, r: Rect) {
        // `of` needs a mutable project, so read from a clone. That is cheap.
        let mut copy = self.doc.project().clone();
        let Some(value) = (e.of)(&mut copy, index) else { return };
        caption(c, cx, r.x, r.y, e.name);
        if field(c, cx, (e.name, index), r, value, e.hint) {
            let value = value.clone();
            let key = format!("{} {index}", e.name);
            self.doc.edit_merged(&format!("Change {}", e.name.to_lowercase()), &key, |p| {
                if let Some(v) = (e.of)(p, index) {
                    *v = value;
                }
            });
        }
    }

    pub(super) fn draw_metadata(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::dusk(cx, c, Spot::Edit, 0.55);
        self.draw_credits(cx, c, Rect::new(30.0, 100.0, 915.0, 960.0));
        self.draw_details(cx, c, Rect::new(975.0, 100.0, 915.0, 400.0));
        self.draw_timing(cx, c, Rect::new(975.0, 530.0, 915.0, 530.0));
    }

    fn draw_credits(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect) {
        card(c, cx, r, 24.0, "Songs", look::CREAM);
        let (x, w) = (r.x + 24.0, r.w - 48.0);
        let half = (w - 20.0) / 2.0;
        let mut y = r.y + 106.0;
        self.entry(cx, c, &MIX_NAME, 0, Rect::new(x, y, w, H));
        y += ROW + 6.0;
        let tracks = self.doc.project().song.tracks.len().min(2);
        for i in 0..tracks {
            let (name, color) = [("SONG A", theme::GREEN), ("SONG B", theme::BLUE)][i.min(1)];
            look::letters(c, &mut cx.fonts, name, vec2(x, y + 7.0), 27.0, Align::Left, color);
            y += 58.0;
            for (n, e) in TRACK.iter().enumerate() {
                let at = Rect::new(x + (n % 2) as f32 * (half + 20.0), y + (n / 2) as f32 * ROW, half, H);
                self.entry(cx, c, e, i, at);
            }
            y += ROW * 2.0 + 4.0;
        }
        let b = Rect::new(x, y + 2.0, 300.0, 48.0);
        if tracks < 2 {
            if button(c, cx, "add track", b, "+ Credit a second song", Look::Plain) {
                self.doc.edit("Credit a second song", |p| p.song.tracks.push(Track::default()));
            }
        } else if button(c, cx, "remove track", b, "Remove song B credit", Look::Plain) {
            self.doc.edit("Remove song B credit", |p| p.song.tracks.truncate(1));
        }
        // Preview of the entry in the song list.
        let song = &self.doc.project().song;
        let (title, artist) = (song.title(), song.artist());
        let box_ = Rect::new(x, r.bottom() - 150.0, w, 126.0);
        caption(c, cx, x, box_.y, "In the song list");
        look::mark(c, Rect::new(box_.x + 24.0, box_.y + 10.0, w - 64.0, 100.0), 4.0, 9.0);
        let title = cx.fonts.fit(Face::Bold, &title, 40.0, w - 50.0);
        theme::label(c, &mut cx.fonts, &title, vec2(x + 26.0, box_.y + 58.0), 40.0, Align::Left, look::CREAM);
        let artist = cx.fonts.fit(Face::Regular, &artist, 26.0, w - 50.0);
        text(c, cx, x + 26.0, box_.y + 98.0, 26.0, rgb(0xf6cfe8), &artist);
    }

    fn draw_details(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect) {
        card(c, cx, r, 24.0, "Details", look::CREAM);
        let (x, w) = (r.x + 24.0, r.w - 48.0);
        let half = (w - 20.0) / 2.0;
        let right = x + half + 20.0;
        let y = r.y + 106.0;
        self.entry(cx, c, &CHARTER, 0, Rect::new(x, y, half, H));
        self.entry(cx, c, &GENRE, 0, Rect::new(right, y, half, H));
        let y = y + ROW + 8.0;
        let length = self.transport.length;
        let mut preview = self.doc.project().song.preview;
        caption(c, cx, x, y, "Preview in the song list starts at");
        if number(
            c,
            cx,
            "preview",
            Rect::new(x, y, half, H),
            &mut preview,
            &Number { range: 0.0..=length, step: 1.0, decimals: 2, unit: "s" },
        ) {
            self.doc.edit_merged("Move the preview", "preview", |p| p.song.preview = preview);
        }
        if button(c, cx, "preview here", Rect::new(right, y, half, H), "Use the playhead", Look::Plain) {
            let at = self.transport.at();
            self.doc.edit("Move the preview", |p| p.song.preview = at);
        }
        let y = y + ROW + 8.0;
        let mut gain = self.doc.project().song.gain as f64 * 100.0;
        caption(c, cx, x, y, "Volume");
        if number(
            c,
            cx,
            "gain",
            Rect::new(x, y, half, H),
            &mut gain,
            &Number { range: 0.0..=400.0, step: 5.0, decimals: 0, unit: "%" },
        ) {
            self.doc.edit_merged("Change volume", "gain", |p| p.song.gain = (gain / 100.0) as f32);
            self.transport.set_gain(cx, (gain / 100.0) as f32);
        }
    }

    fn draw_timing(&mut self, cx: &mut Cx, c: &mut Canvas, r: Rect) {
        card(c, cx, r, 24.0, "Timing", look::CREAM);
        let (x, w) = (r.x + 24.0, r.w - 48.0);
        if self.doc.project().mix.is_some() {
            return self.draw_mix_timing(cx, c, x, r.y + 100.0);
        }
        let half = (w - 20.0) / 2.0;
        let right = x + half + 20.0;
        let y = r.y + 106.0;
        let tempo = self.tempo();
        let mut offset = tempo.offset * 1000.0;
        caption(c, cx, x, y, "First beat at");
        if number(
            c,
            cx,
            "offset",
            Rect::new(x, y, half, H),
            &mut offset,
            &Number { range: -10_000.0..=600_000.0, step: 10.0, decimals: 0, unit: "ms" },
        ) {
            self.doc.edit_merged("Move the first beat", "offset", |p| p.song.tempo.offset = offset / 1000.0);
        }
        if button(c, cx, "beat here", Rect::new(right, y, half, H), "Use the playhead", Look::Plain) {
            let at = self.transport.at();
            self.doc.edit("Move the first beat", |p| p.song.tempo.offset = at);
        }
        let y = y + ROW + 8.0;
        caption(c, cx, x, y, "Tempo");
        if let [only] = tempo.changes[..] {
            let mut bpm = only.bpm;
            let rule = Number { range: 20.0..=400.0, step: 1.0, decimals: 3, unit: "BPM" };
            if number(c, cx, "bpm", Rect::new(x, y, half, H), &mut bpm, &rule) {
                self.set_bpm(bpm, "bpm");
            }
            let quarter = (half - 20.0) / 2.0;
            for (i, (name, k)) in [("Half", 0.5), ("Double", 2.0)].into_iter().enumerate() {
                let to = only.bpm * k;
                let look = if rule.range.contains(&to) { Look::Plain } else { Look::Off };
                if button(c, cx, name, Rect::new(right + i as f32 * (quarter + 20.0), y, quarter, H), name, look) {
                    self.set_bpm(to, name);
                    self.doc.settle();
                }
            }
        } else {
            text(
                c,
                cx,
                x,
                y + 34.0,
                26.0,
                look::CREAM,
                &format!("{} tempo changes, from {:.1} BPM", tempo.changes.len() - 1, tempo.changes[0].bpm),
            );
        }
        let y = y + ROW + 30.0;
        let facts = [
            ("Length", stamp(self.transport.length)),
            (
                "Bars",
                format!(
                    "{:.0}",
                    ((tempo.beat(self.transport.length) - tempo.beat(0.0).max(0.0)) / 4.0 - 1e-6).ceil().max(0.0)
                ),
            ),
        ];
        for (i, (name, value)) in facts.iter().enumerate() {
            text(c, cx, x, y + 38.0 * i as f32, 24.0, look::DUST, name);
            text(c, cx, x + 130.0, y + 38.0 * i as f32, 24.0, look::CREAM, value);
        }
        text(c, cx, x, r.bottom() - 34.0, 22.0, look::DUST, "Notes stay on their beats when the timing changes.");
    }

    /// Read only, the mix sets the tempo.
    fn draw_mix_timing(&mut self, cx: &mut Cx, c: &mut Canvas, x: f32, y: f32) {
        let tempo = self.tempo();
        let bars = ((tempo.beat(self.transport.length) - tempo.beat(0.0).max(0.0)) / 4.0 - 1e-6).ceil().max(0.0);
        let facts = [
            ("Tempo", format!("{:.2} BPM", tempo.changes[0].bpm)),
            ("Length", stamp(self.transport.length)),
            ("Bars", format!("{bars:.0}")),
        ];
        for (i, (name, value)) in facts.iter().enumerate() {
            text(c, cx, x, y + 40.0 * i as f32, 26.0, look::DUST, name);
            text(c, cx, x + 140.0, y + 40.0 * i as f32, 26.0, look::CREAM, value);
        }
        if button(c, cx, "to mix", Rect::new(x, y + 118.0, 240.0, H), "Open Mix", Look::Plain) {
            self.tab = super::Tab::Mix;
        }
    }

    fn set_bpm(&mut self, bpm: f64, key: &str) {
        self.doc.edit_merged("Change tempo", key, |p| {
            if let [only] = &mut p.song.tempo.changes[..] {
                only.bpm = bpm;
            }
        });
    }
}
