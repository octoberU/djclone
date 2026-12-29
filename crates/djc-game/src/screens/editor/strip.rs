//! Note strip: the chart lying flat, for edits too fine for the highway. Time runs to the right under a
//! fixed playhead.

use super::art;
use super::tools::{Aim, Grid, Row};
use super::transport::SNAPS;
use crate::app::Cx;
use crate::highway::palette;
use crate::look;
use djc_analysis::Waveform;
use djc_core::{Chart, FaderPos, Lane, PPQ, TempoMap, Tick};
use djc_edit::notes::{self, Item, Phrase};
use djc_ui::{Align, Canvas, Color, Face, Paint, Pattern, Rect, Vec2, rgb, rgba, vec2};

pub const AREA: Rect = Rect::new(30.0, 876.0, 1860.0, 206.0);
/// Row names are left of this.
const NOTES: Rect = Rect::new(AREA.x + 112.0, AREA.y, AREA.w - 112.0, AREA.h);
const RULER: f32 = 24.0;
/// Top and height of each row, relative to `AREA`.
const ROWS: [(f32, f32); 6] = [(24.0, 36.0), (62.0, 34.0), (96.0, 34.0), (130.0, 34.0), (166.0, 20.0), (186.0, 20.0)];
/// Playhead position as a fraction of the width.
const PLAYHEAD: f32 = 0.3;
/// Layout units per second.
pub const ZOOM: std::ops::RangeInclusive<f32> = 40.0..=1200.0;
/// Radius of a tap, and the grab distance.
const GEM: f32 = 13.0;
/// Width of a spike of the crossfader.
const SPIKE: f32 = 13.0;

pub struct Strip<'a> {
    pub tempo: &'a TempoMap,
    pub now: f64,
    pub zoom: f32,
    /// Snap lines per beat.
    pub per_beat: i32,
}

fn row(r: Row) -> Rect {
    let (y, h) = ROWS[r as usize];
    Rect::new(NOTES.x, NOTES.y + y, NOTES.w, h)
}

fn middle(r: Row) -> f32 {
    row(r).center().y
}

fn phrase_bar(p: Phrase, a: f32, b: f32) -> Rect {
    let r = row(match p {
        Phrase::Euphoria => Row::Euphoria,
        Phrase::Effects => Row::Effects,
        Phrase::Mixing => Row::Fader,
        Phrase::GreenCue => Row::Green,
        Phrase::BlueCue => Row::Blue,
    });
    Rect::new(a, r.y + 2.0, b - a, r.h - 4.0)
}

impl Strip<'_> {
    fn x(&self, tick: Tick) -> f32 {
        self.x_at(self.tempo.seconds(tick))
    }
    fn x_at(&self, seconds: f64) -> f32 {
        NOTES.x + NOTES.w * PLAYHEAD + ((seconds - self.now) * self.zoom as f64) as f32
    }
    pub fn time(&self, x: f32) -> f64 {
        self.now + ((x - NOTES.x - NOTES.w * PLAYHEAD) / self.zoom) as f64
    }
    fn visible(&self) -> (Tick, Tick) {
        let tick = |x: f32| self.tempo.ticks(self.time(x)) as Tick;
        (tick(NOTES.x - 30.0), tick(NOTES.right() + 30.0))
    }

    #[cfg(test)]
    pub fn point(&self, tick: Tick, row: Row) -> Vec2 {
        vec2(self.x(tick), middle(row))
    }

    pub fn ruler() -> Rect {
        Rect::new(NOTES.x, NOTES.y, NOTES.w, RULER)
    }
    pub fn field() -> Rect {
        Rect::new(NOTES.x, NOTES.y + RULER, NOTES.w, NOTES.h - RULER)
    }

    pub fn aim(&self, at: Vec2, grid: Grid) -> Aim {
        let mut row_at = Row::Fader;
        for r in Row::ALL {
            if at.y >= row(r).y {
                row_at = r;
            }
        }
        let fader = row(Row::Fader);
        let side = match row_at {
            Row::Green => FaderPos::Left,
            Row::Blue => FaderPos::Right,
            Row::Fader if at.y < fader.y + fader.h / 3.0 => FaderPos::Left,
            Row::Fader if at.y > fader.y + fader.h * 2.0 / 3.0 => FaderPos::Right,
            _ => FaderPos::Center,
        };
        let time = self.time(at.x);
        Aim {
            exact: self.tempo.ticks(time),
            grid,
            row: row_at,
            lane: row_at.lane(),
            side,
            reach: super::tools::ticks_in(self.tempo, time, (GEM / self.zoom) as f64),
            flat: true,
        }
    }

    pub fn draw(&self, cx: &mut Cx, c: &mut Canvas, chart: &Chart, wave: Option<&Waveform>) {
        c.rect(AREA, 0.0, Paint::from(look::WELL).stroke(1.5, look::LINE).shadow(0.0, 0.0, 18.0, rgba(0, 0.8)));
        for (r, name, color) in [
            (Row::Fader, "Crossfader", look::DUST),
            (Row::Green, "Green", palette::beam(Lane::Green).band),
            (Row::Red, "Red", palette::beam(Lane::Red).band),
            (Row::Blue, "Blue", palette::beam(Lane::Blue).band),
            (Row::Euphoria, "Euphoria", art::phrase_color(Phrase::Euphoria)),
            (Row::Effects, "Effects", art::phrase_color(Phrase::Effects)),
        ] {
            c.text(
                &mut cx.fonts,
                Face::Regular,
                name,
                vec2(NOTES.x - 12.0, middle(r) + 6.0),
                18.0,
                Align::Right,
                color,
            );
        }
        c.scope(|c| {
            c.clip(NOTES);
            self.draw_ground(c, chart, wave);
            self.draw_lines(cx, c);
            self.draw_fader(c, chart, 1.0);
            self.draw_things(cx, c, chart, chart, 1.0);
            let x = self.x_at(self.now);
            c.rect(
                Rect::new(x - 1.5, NOTES.y, 3.0, NOTES.h),
                1.0,
                Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.3)),
            );
        });
    }

    fn draw_ground(&self, c: &mut Canvas, chart: &Chart, wave: Option<&Waveform>) {
        for lane in Lane::ALL {
            c.rect(row(Row::of(lane)).grow(-1.0), 0.0, palette::dim(lane).scale(0.55));
        }
        if let Some(w) = wave {
            let (top, bottom) = (row(Row::Green).y, row(Row::Blue).bottom());
            let (mid, half) = ((top + bottom) / 2.0, (bottom - top) / 2.0);
            const COLUMN: f32 = 3.0;
            for i in 0..(NOTES.w / COLUMN) as i32 {
                let x = NOTES.x + i as f32 * COLUMN;
                let (lo, hi) = w.range(self.time(x), self.time(x + COLUMN));
                c.rect(
                    Rect::new(x, mid - hi * half, COLUMN - 0.8, ((hi - lo) * half).max(1.0)),
                    0.0,
                    rgba(0xffffff, 0.11),
                );
            }
        }
        // Hatch over lanes that are closed.
        for (from, to, pos) in self.stretches(chart) {
            for lane in Lane::ALL.into_iter().filter(|&l| !pos.lane_audible(l)) {
                let r = row(Row::of(lane));
                c.rect(
                    Rect::new(from, r.y, to - from, r.h),
                    0.0,
                    Paint::from(rgba(0x050505, 0.8)).pattern(Pattern::Hatch(9.0, 0.12)),
                );
            }
        }
    }

    fn draw_lines(&self, cx: &mut Cx, c: &mut Canvas) {
        let (from, to) = self.visible();
        let step = PPQ / self.per_beat;
        for n in (from.max(0) / step)..=(to.max(0) / step) {
            let x = self.x(n * step);
            let beat = n % self.per_beat == 0;
            let bar = n % (4 * self.per_beat) == 0;
            // Skip lines that would be too close together.
            let room = self.x(n * step + if beat { PPQ } else { step }) - x;
            if !bar && room < 7.0 {
                continue;
            }
            let color = art::beat_color(n, self.per_beat).fade(if bar {
                0.75
            } else if beat {
                0.4
            } else {
                0.32
            });
            let top = if bar { NOTES.y } else { NOTES.y + RULER };
            c.rect(
                Rect::new(x - if bar { 1.25 } else { 0.75 }, top, if bar { 2.5 } else { 1.5 }, NOTES.bottom() - top),
                0.0,
                color,
            );
            if bar {
                c.text(
                    &mut cx.fonts,
                    Face::Regular,
                    &format!("{}", n / self.per_beat / 4 + 1),
                    vec2(x + 8.0, NOTES.y + 18.0),
                    17.0,
                    Align::Left,
                    look::DUST,
                );
            }
        }
    }

    /// Ranges between crossfader moves, in x.
    fn stretches(&self, chart: &Chart) -> Vec<(f32, f32, FaderPos)> {
        let ends = (NOTES.x - 10.0, NOTES.right() + 10.0);
        let moves =
            std::iter::once((ends.0, FaderPos::Center)).chain(chart.fader.iter().map(|f| (self.x(f.tick), f.pos)));
        let nexts = chart.fader.iter().map(|f| self.x(f.tick)).chain([ends.1]);
        moves
            .zip(nexts)
            .map(|((from, pos), to)| (from.max(ends.0), to.min(ends.1), pos))
            .filter(|s| s.0 < s.1)
            .collect()
    }

    fn fader_y(pos: FaderPos) -> f32 {
        let r = row(Row::Fader);
        r.center().y + (pos as i32 - 1) as f32 * (r.h / 2.0 - 7.0)
    }

    fn draw_fader(&self, c: &mut Canvas, chart: &Chart, strength: f32) {
        let mut before = None;
        for (from, to, pos) in self.stretches(chart) {
            let y = Self::fader_y(pos);
            if let Some(y0) = before {
                c.line(vec2(from, y0), vec2(from, y), 2.0, rgba(0xffffff, 0.45 * strength));
            }
            c.line(vec2(from, y), vec2(to, y), 4.0, art::fader_color(pos).fade(strength));
            before = Some(y);
        }
        for s in &chart.spikes {
            let (x, base) = (self.x(s.tick), Self::fader_y(notes::fader_at(chart, s.tick)));
            if NOTES.contains(vec2(x, NOTES.y)) {
                let tip = Self::fader_y(s.pos);
                art::point(c, vec2(x, base), vec2(x, tip), SPIKE, art::fader_color(s.pos).fade(strength));
            }
        }
        for f in &chart.fader {
            let x = self.x(f.tick);
            if NOTES.contains(vec2(x, NOTES.y)) {
                let knob = Rect::centered(vec2(x, Self::fader_y(f.pos)), 11.0, 15.0);
                c.rect(
                    knob,
                    3.0,
                    Paint::from(rgb(0xf0f0f0).fade(strength)).stroke(2.0, art::fader_color(f.pos).fade(strength)),
                );
            }
        }
    }

    /// Draws `part`. Notes in a euphoria phrase of `chart` are white.
    fn draw_things(&self, cx: &mut Cx, c: &mut Canvas, part: &Chart, chart: &Chart, strength: f32) {
        let (from, to) = self.visible();
        c.scope(|c| {
            c.fade(strength);
            for p in Phrase::ALL {
                for s in p.of(part).iter().filter(|s| s.tick < to && s.tick + s.len > from) {
                    let (a, b) = (self.x(s.tick), self.x(s.tick + s.len));
                    let color = art::phrase_color(p);
                    // The moves of the crossfader can be seen through it.
                    let fill = if p == Phrase::Mixing { color.fade(0.16) } else { color.scale(0.45) };
                    c.rect(phrase_bar(p, a, b), 4.0, Paint::from(fill).stroke(1.5, color));
                }
            }
            for e in part.effects.iter().filter(|e| e.span.tick < to && e.span.tick + e.span.len > from) {
                // Name of the zone, kept in view, in the color of its lane.
                let bar =
                    phrase_bar(Phrase::Effects, self.x(e.span.tick).max(NOTES.x), self.x(e.span.tick + e.span.len));
                let color = e.lane.map_or(rgb(0xffffff), |l| crate::highway::palette::beam(l).core);
                c.scope(|c| {
                    c.clip(bar);
                    c.text(
                        &mut cx.fonts,
                        Face::Regular,
                        e.effect.name(),
                        vec2(bar.x + 6.0, bar.bottom() - 2.0),
                        15.0,
                        Align::Left,
                        color,
                    );
                });
            }
            for n in part.notes.iter().filter(|n| n.tick < to && n.tick + n.kind.len() >= from) {
                let white = chart.euphoria.iter().any(|s| (s.tick..s.tick + s.len).contains(&n.tick));
                art::note(c, &mut cx.fonts, n, white, |t| self.x(t), middle(Row::of(n.lane)), GEM);
            }
        });
    }

    /// Items that are not in the chart, or not yet.
    pub fn ghost(&self, cx: &mut Cx, c: &mut Canvas, part: &Chart, fader: Option<&Chart>, strength: f32) {
        c.scope(|c| {
            c.clip(NOTES);
            if let Some(chart) = fader {
                let r = row(Row::Fader);
                c.rect(r.grow(-1.0), 0.0, rgb(0x18121b));
                self.draw_fader(c, chart, 0.9);
            }
            self.draw_things(cx, c, part, part, strength);
        });
    }

    pub fn outline(&self, c: &mut Canvas, part: &Chart, color: Color) {
        let (from, to) = self.visible();
        c.scope(|c| {
            c.clip(NOTES);
            for (i, a, b) in notes::extents(part).filter(|e| e.1 < to && e.2 > from) {
                let (a, b) = (self.x(a), self.x(b));
                let r = match i {
                    Item::Note(_, lane) => Rect::new(
                        a - GEM,
                        middle(Row::of(lane)) - GEM,
                        b - a + if b > a { GEM } else { 2.0 * GEM },
                        2.0 * GEM,
                    ),
                    Item::Fade(tick) => Rect::centered(vec2(a, Self::fader_y(notes::fader_at(part, tick))), 11.0, 15.0),
                    Item::Spike(_) => Rect::centered(vec2(a, middle(Row::Fader)), SPIKE, row(Row::Fader).h - 8.0),
                    Item::Phrase(p, _) => phrase_bar(p, a, b),
                };
                c.rect(r.grow(3.0), 6.0, Paint::none().stroke(2.5, color).glow(5.0, color.fade(0.35)));
            }
        });
    }

    pub fn frame(&self, c: &mut Canvas, a: &Aim, b: &Aim) {
        let x = |t: f64| self.x_at(self.tempo.seconds_f(t));
        let (top, bottom) = (row(a.row.min(b.row)), row(a.row.max(b.row)));
        let (x0, x1) = (x(a.exact.min(b.exact)), x(a.exact.max(b.exact)));
        c.scope(|c| {
            c.clip(NOTES);
            c.rect(
                Rect::new(x0, top.y, (x1 - x0).max(1.0), bottom.bottom() - top.y),
                2.0,
                Paint::from(look::ACID.fade(0.12)).stroke(1.5, look::ACID),
            );
        });
    }
}

pub fn per_beat(snap: usize) -> i32 {
    SNAPS[snap].0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_finds_what_is_drawn() {
        let tempo = TempoMap::constant(120.0, 0.5);
        let s = Strip { tempo: &tempo, now: 3.0, zoom: 200.0, per_beat: 4 };
        let grid = Grid { step: PPQ / 4, free: false };
        for (r, side) in [
            (Row::Green, FaderPos::Left),
            (Row::Red, FaderPos::Center),
            (Row::Blue, FaderPos::Right),
            (Row::Euphoria, FaderPos::Center),
        ] {
            let aim = s.aim(vec2(s.x(2400) + 3.0, middle(r)), grid);
            assert_eq!((aim.tick(), aim.row, aim.lane, aim.side), (2400, r, r.lane(), side));
        }
        for pos in [FaderPos::Left, FaderPos::Center, FaderPos::Right] {
            let aim = s.aim(vec2(500.0, Strip::fader_y(pos)), grid);
            assert_eq!((aim.row, aim.side), (Row::Fader, pos));
        }
    }
}
