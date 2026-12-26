//! A whole section on a card: three lanes, what the crossfader lets through, and the notes.

use crate::app::Cx;
use crate::highway::palette;
use crate::look;
use crate::screens::editor::art;
use djc_core::{Chart, FaderPos, Lane, PPQ, Tick};
use djc_edit::notes::fader_at;
use djc_ui::{Canvas, Paint, Rect, rgb, rgba, vec2};

/// `now` is the place of the playhead, from 0 to 1.
pub fn draw(c: &mut Canvas, cx: &mut Cx, r: Rect, chart: &Chart, (from, to): (Tick, Tick), now: Option<f32>) {
    c.rect(r, 3.0, Paint::from(look::WELL).stroke(1.0, look::LINE));
    // Room for a note at both ends.
    let inner = Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h - 8.0);
    let x_of = |t: Tick| inner.x + (t - from) as f32 / (to - from).max(1) as f32 * inner.w;
    let row = inner.h / 3.0;
    let y_of = |lane: Lane| inner.y + (lane.index() as f32 + 0.5) * row;
    for beat in 0..=(to - from) / PPQ {
        let bar = beat % 4 == 0;
        let (x, w) = (x_of(from + beat * PPQ), if bar { 2.0 } else { 1.0 });
        c.rect(Rect::new(x - w / 2.0, r.y + 1.0, w, r.h - 2.0), 0.0, rgba(0xffffff, if bar { 0.17 } else { 0.05 }));
    }
    // Lanes are bright while they are heard.
    let changes = chart.fader.iter().map(|f| f.tick).filter(|t| (from + 1..to).contains(t));
    let stops: Vec<Tick> = std::iter::once(from).chain(changes).chain([to]).collect();
    for lane in Lane::ALL {
        let color = palette::vivid(lane);
        for w in stops.windows(2) {
            let heard = lane == Lane::Red || fader_at(chart, w[0]).lane_audible(lane);
            let part = Rect::new(x_of(w[0]) + 1.0, y_of(lane) - 3.0, x_of(w[1]) - x_of(w[0]) - 2.0, 6.0);
            c.rect(part, 3.0, color.fade(if heard { 0.40 } else { 0.07 }));
        }
        for e in chart.effects.iter().filter(|e| e.lane.is_none_or(|l| l == lane)) {
            let (a, b) = (x_of(e.span.tick), x_of(e.span.tick + e.span.len));
            c.rect(Rect::new(a, y_of(lane) - 8.0, b - a, 16.0), 8.0, Paint::from(rgb(0xf08a18).fade(0.45)));
        }
    }
    for s in &chart.free_fader {
        for lane in [Lane::Green, Lane::Blue] {
            let r = Rect::new(x_of(s.tick), y_of(lane) - 8.0, x_of(s.tick + s.len) - x_of(s.tick), 16.0);
            let color = palette::vivid(lane);
            c.rect(r, 7.0, Paint::from(palette::body(lane).scale(0.5)).stroke(1.8, color.fade(0.9)));
        }
    }
    // Where the crossfader should be pushed out in there.
    let free = |t: Tick| chart.free_at(t);
    for w in stops.windows(2).filter(|w| free(w[0])) {
        let lane = match fader_at(chart, w[0]) {
            FaderPos::Left => Lane::Green,
            FaderPos::Center => continue,
            FaderPos::Right => Lane::Blue,
        };
        let r = Rect::new(x_of(w[0]) + 2.0, y_of(lane) - 3.0, x_of(w[1]) - x_of(w[0]) - 4.0, 6.0);
        c.rect(r, 3.0, palette::beam(lane).core.fade(0.8));
    }
    for s in chart.spikes.iter().filter(|s| !free(s.tick)) {
        // A gap in the lane that is cut for a moment.
        let cut = if s.pos == FaderPos::Left { Lane::Blue } else { Lane::Green };
        c.rect(Rect::centered(vec2(x_of(s.tick), y_of(cut)), 7.0, 15.0), 2.0, look::ACID.fade(0.9));
    }
    for n in &chart.notes {
        art::note(c, &mut cx.fonts, n, false, x_of, y_of(n.lane), (row * 0.46).min(9.5));
    }
    if let Some(k) = now {
        let x = inner.x + k.clamp(0.0, 1.0) * inner.w;
        let line = Paint::from(look::CREAM).glow(6.0, rgba(0xffffff, 0.45));
        c.rect(Rect::new(x - 1.5, r.y - 3.0, 3.0, r.h + 6.0), 1.5, line);
    }
}
