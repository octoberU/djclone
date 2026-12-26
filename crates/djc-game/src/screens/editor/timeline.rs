//! Bottom bar: play button, time, waveform with the playhead, snap.

use super::transport::{SNAPS, bar_beat, stamp};
use super::{BOTTOM, Editor};
use crate::app::Cx;
use crate::widgets::{Look, button, text};
use crate::{look, theme};
use djc_ui::{Align, Canvas, Cursor, Face, Id, Paint, Rect, rgb, rgba, vec2};

const STRIP: Rect = Rect::new(400.0, BOTTOM + 14.0, 1250.0, 82.0);
const COLUMN: f32 = 2.5;

impl Editor {
    pub(super) fn draw_timeline(&mut self, cx: &mut Cx, c: &mut Canvas) {
        look::shelf(c, BOTTOM, 220.0, false);
        let playing = self.transport.playing();
        let look = if self.transport.music.is_some() { Look::Main } else { Look::Off };
        if button(
            c,
            cx,
            "play",
            Rect::new(30.0, BOTTOM + 24.0, 130.0, 62.0),
            if playing { "PAUSE" } else { "PLAY" },
            look,
        ) {
            self.transport.toggle(cx);
        }
        let tempo = self.tempo();
        let at = self.transport.at();
        c.text(&mut cx.fonts, Face::Bold, &stamp(at), vec2(184.0, BOTTOM + 53.0), 34.0, Align::Left, look::CREAM);
        let place = format!("Bar {}   {:.1} BPM", bar_beat(&tempo, at), tempo.bpm_at(at));
        text(c, cx, 184.0, BOTTOM + 84.0, 21.0, look::DUST, &place);
        self.draw_strip(cx, c);
        if self.assist.is_none() {
            self.draw_snap(cx, c);
        }
    }

    fn draw_strip(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let r = STRIP;
        let length = self.transport.length.max(0.1);
        c.rect(r, 2.0, Paint::from(look::WELL).stroke(1.5, look::LINE));
        let x_of = |t: f64| r.x + (t / length).clamp(0.0, 1.0) as f32 * r.w;
        let now = x_of(self.transport.at());
        let columns = (r.w / COLUMN) as usize;
        if let Some(w) = &self.waves {
            let per = length / columns as f64;
            for i in 0..columns {
                let (lo, hi) = w.all.range(i as f64 * per, (i + 1) as f64 * per);
                // Leaves room for the notes along the bottom.
                let (half, middle) = (r.h * 0.34, r.center().y);
                let x = r.x + i as f32 * COLUMN;
                let (y0, y1) = (middle - hi * half, middle - lo * half);
                c.rect(
                    Rect::new(x, y0, COLUMN - 0.7, (y1 - y0).max(1.0)),
                    0.0,
                    if x < now { rgb(0xd21fa2) } else { rgb(0x75677a) },
                );
            }
        } else if self.loading.is_some() || self.drawing_waves.is_some() {
            text(c, cx, r.x + 20.0, r.y + 40.0, 22.0, look::DUST, "Loading sound…");
        }
        // Notes and the preview start.
        if let Some(chart) = self.chart() {
            let tempo = self.tempo();
            let mut last = f32::MIN;
            let notes = chart.notes.iter().map(|n| (tempo.seconds(n.tick), tempo.seconds(n.tick + n.kind.len())));
            // Skip notes outside the ends of the mix.
            for (start, end) in notes.filter(|n| n.0 > -1e-6 && n.0 < length) {
                let x = x_of(start);
                if x - last >= 2.0 || end - start > 0.5 {
                    c.rect(Rect::new(x, r.bottom() - 10.5, (x_of(end) - x).max(1.5), 7.0), 0.0, look::ACID.fade(0.75));
                    last = x;
                }
            }
        }
        let preview = x_of(self.doc.project().song.preview);
        c.rect(Rect::new(preview - 1.0, r.y, 2.0, r.h), 0.0, theme::BLUE.fade(0.8));
        c.rect(
            Rect::new(now - 1.5, r.y - 6.0, 3.0, r.h + 12.0),
            1.0,
            Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.3)),
        );

        let t = cx.desk.touch(Id::new("strip"), r.grow(6.0));
        if t.hover || t.held {
            cx.desk.cursor = Cursor::Hand;
        }
        if t.started {
            self.resume = self.transport.playing();
            self.transport.pause(cx);
        }
        if t.started || t.held {
            let to = ((cx.desk.pointer.x - r.x) / r.w) as f64 * length;
            self.transport.seek(cx, to);
        } else if std::mem::take(&mut self.resume) {
            self.transport.play(cx);
        }
    }

    fn draw_snap(&mut self, cx: &mut Cx, c: &mut Canvas) {
        let snap = self.transport.snap;
        let r = Rect::new(1680.0, BOTTOM + 38.0, 210.0, 48.0);
        text(c, cx, r.x, r.y - 11.0, 20.0, look::DUST, "Beat snap");
        let b = r.h;
        if button(c, cx, "snap-", Rect::new(r.x, r.y, b, b), "<", if snap > 0 { Look::Plain } else { Look::Off }) {
            self.transport.snap -= 1;
        }
        if button(
            c,
            cx,
            "snap+",
            Rect::new(r.right() - b, r.y, b, b),
            ">",
            if snap + 1 < SNAPS.len() { Look::Plain } else { Look::Off },
        ) {
            self.transport.snap += 1;
        }
        let name = SNAPS[self.transport.snap].1;
        c.text(&mut cx.fonts, Face::Bold, name, vec2(r.center().x, r.y + 33.0), 26.0, Align::Center, look::ACID);
    }
}
