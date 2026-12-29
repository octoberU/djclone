//! Flat drawings of notes, crossfades and phrases for the note strip and the toolbar.

use crate::highway::palette;
use crate::theme;
use djc_core::{FaderPos, Lane, Note, NoteKind, ScratchDir, Tick};
use djc_edit::notes::Phrase;
use djc_ui::{Align, Canvas, Color, Face, Fonts, Mat3, Paint, Rect, ShapeKind, Vec2, icon, rgb, rgba, vec2};

/// The lane's colors, or white inside a euphoria phrase.
fn colors(lane: Lane, white: bool) -> (Color, Color) {
    if white { (rgb(0x5d6178), rgb(0xffffff)) } else { (palette::body(lane), palette::beam(lane).band) }
}

/// `r` is half the height. `x_of` maps ticks to x.
pub fn note(c: &mut Canvas, fonts: &mut Fonts, n: &Note, white: bool, x_of: impl Fn(Tick) -> f32, y: f32, r: f32) {
    let (body, line) = colors(n.lane, white);
    let (a, b) = (x_of(n.tick), x_of(n.tick + n.kind.len()));
    let channel = |c: &mut Canvas, half: f32| {
        c.rect(
            Rect::new(a - half, y - half, b - a + half, 2.0 * half),
            half * 0.6,
            Paint::from(body.scale(0.8)).stroke(2.0, line),
        )
    };
    let arrows = |c: &mut Canvas, fonts: &mut Fonts, x: f32, dir: ScratchDir, size: f32| {
        let sign = match dir {
            ScratchDir::Any => icon::SCRATCH,
            ScratchDir::Up => icon::SCRATCH_UP,
            ScratchDir::Down => icon::SCRATCH_DOWN,
        };
        c.text(fonts, Face::Digits, &sign.to_string(), vec2(x, y + size * 0.5), size, Align::Center, Color::WHITE);
    };
    match n.kind {
        NoteKind::Tap => gem(c, a, y, r, body),
        NoteKind::Hold { .. } => {
            channel(c, r * 0.72);
            gem(c, a, y, r, body);
        }
        NoteKind::Scratch { len, step, dir } => {
            channel(c, r);
            let count = (len / step.max(1)).max(1);
            // Skip arrows that would overlap.
            let every = (r * 1.3 / ((b - a) / count as f32).max(0.1)).ceil().max(1.0) as i32;
            for i in (0..count).step_by(every as usize) {
                arrows(c, fonts, x_of(n.tick + i * len / count), dir, r * 1.15);
            }
        }
        NoteKind::SlowScratch { dir, .. } => {
            channel(c, r);
            // One arrow as long as the note, pointing right for up.
            let (tail, tip) = if dir == ScratchDir::Down { (b - 5.0, a - r + 5.0) } else { (a - r + 5.0, b - 5.0) };
            let (way, head) = ((tip - tail).signum(), (r * 0.7).min((b - a + r) * 0.4));
            c.line(vec2(tail, y), vec2(tip - way * head * 0.8, y), 3.0, Color::WHITE);
            point(c, vec2(tip - way * head, y), vec2(tip, y), 1.6 * head, Color::WHITE);
        }
        NoteKind::Freestyle { .. } => {
            let band = Rect::new(a, y - r, (b - a).max(2.0), 2.0 * r);
            c.rect(band, r * 0.8, Paint::from(body.scale(0.45)).stroke(2.4, line.mix(Color::WHITE, 0.45)));
        }
        NoteKind::FreeScratch { .. } => {
            channel(c, r * 0.72);
            c.rect(Rect::centered(vec2(a, y), 2.0 * r, 2.0 * r), r * 0.35, Paint::from(body).stroke(2.0, Color::WHITE));
            arrows(c, fonts, a, ScratchDir::Any, r * 1.15);
        }
    }
}

/// A triangle standing on `foot`.
pub fn point(c: &mut Canvas, foot: Vec2, tip: Vec2, wide: f32, color: Color) {
    let d = tip - foot;
    c.scope(|c| {
        c.transform(Mat3::from_translation((foot + tip) / 2.0) * Mat3::from_angle(d.to_angle()));
        c.shape(ShapeKind::Triangle, Rect::centered(Vec2::ZERO, d.length(), wide), 0.0, [0.0; 4], color);
    });
}

fn gem(c: &mut Canvas, x: f32, y: f32, r: f32, body: Color) {
    let p = vec2(x, y);
    c.circle(p, r, Paint::from(rgb(0xb8b8b8)).shadow(0.0, 1.0, 3.0, rgba(0, 0.8)));
    c.circle(p, r * 0.84, body);
    c.arc(p, r * 0.76, r * 0.3, 0.0, 1.0, Color::WHITE);
}

/// Green is the top row of the strip, so left is up.
pub fn fader_color(pos: FaderPos) -> Color {
    match pos {
        FaderPos::Left => theme::GREEN,
        FaderPos::Center => rgb(0xd0d0d0),
        FaderPos::Right => theme::BLUE,
    }
}

pub fn phrase_color(p: Phrase) -> Color {
    match p {
        Phrase::Euphoria => rgb(0xc4c8ff),
        Phrase::Effects => rgb(0xf08a18),
        Phrase::Mixing => rgb(0xd8f26a),
        Phrase::GreenCue => palette::vivid(Lane::Green),
        Phrase::BlueCue => palette::vivid(Lane::Blue),
    }
}

/// Beat line colors by subdivision, as in osu!. `n` is the line number from the first beat.
pub fn beat_color(n: i32, per_beat: i32) -> Color {
    let within = n.rem_euclid(per_beat);
    if within == 0 {
        return rgb(0xffffff);
    }
    // Reduce the fraction to find the coarsest subdivision with this line.
    let mut gcd = (within, per_beat);
    while gcd.0 != 0 {
        gcd = (gcd.1 % gcd.0, gcd.0);
    }
    match per_beat / gcd.1 {
        2 => rgb(0xe8402c),
        3 => rgb(0xb060e8),
        4 => rgb(0x3f8cf0),
        6 => rgb(0xd070b0),
        8 => rgb(0xe0c830),
        _ => rgb(0x8a8a8a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_have_the_color_of_their_simplest_division() {
        assert_eq!(beat_color(16, 16), beat_color(0, 1));
        assert_eq!(beat_color(8, 16), beat_color(1, 2));
        assert_eq!(beat_color(12, 16), beat_color(3, 4));
        assert_eq!(beat_color(4, 12), beat_color(1, 3));
        assert_ne!(beat_color(2, 12), beat_color(4, 12));
    }
}
