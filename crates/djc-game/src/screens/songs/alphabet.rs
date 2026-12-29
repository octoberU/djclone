//! A separate A-Z index for each section of the mix board.

use super::Section;
use crate::app::Cx;
use crate::look;
use djc_ui::anim::Ease;
use djc_ui::{Align, Canvas, Color, Face, Paint, Pattern, Rect, ShapeKind, Vec2, rgb, rgba, vec2};

const LETTERS: &str = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// The strip slides out from behind the board, leaving the song rows in place.
#[derive(Default)]
pub(super) struct Slide {
    remaining: f32,
    open: f32,
}

impl Slide {
    pub fn show(&mut self) {
        self.remaining = 1.25;
    }

    pub fn tick(&mut self, dt: f32) {
        let movement = if self.remaining > 0.0 { dt / 0.16 } else { -dt / 0.22 };
        self.open = (self.open + movement).clamp(0.0, 1.0);
        self.remaining = (self.remaining - dt).max(0.0);
    }

    fn amount(&self) -> f32 {
        Ease::OutCubic.at(self.open)
    }
}

#[derive(Default)]
pub(super) struct Dial {
    last: Option<f32>,
    travel: f32,
}

impl Dial {
    pub fn turn(&mut self, value: f32) -> i32 {
        if !(-1.0..=1.0).contains(&value) {
            return 0;
        }
        let Some(last) = self.last.replace(value) else { return 0 };
        // Take the short path across the +1/-1 seam. Keep signed fractions of
        // a letter so jitter cancels and a full revolution gives 26 steps.
        let delta = (value - last + 1.0).rem_euclid(2.0) - 1.0;
        self.travel += delta * 13.0;
        let steps = self.travel as i32;
        self.travel -= steps as f32;
        steps
    }
}

fn initial(title: &str) -> usize {
    match title.trim_start().as_bytes().first().map(u8::to_ascii_uppercase) {
        Some(c @ b'A'..=b'Z') => usize::from(c - b'A') + 1,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
struct Letter {
    section: usize,
    code: usize,
    first: usize,
}

pub(super) struct Alphabet {
    pub slide: Slide,
    letters: Vec<Letter>,
    /// Index of the corresponding letter for every song, including duplicates.
    by_row: Vec<usize>,
}

impl Alphabet {
    pub fn new(sections: &[Section], titles: impl Iterator<Item = String>) -> Self {
        let codes: Vec<_> = titles.map(|t| initial(&t)).collect();
        let mut letters = Vec::new();
        let mut by_row = vec![0; codes.len()];
        for (section, group) in sections.iter().enumerate() {
            let mut first = [None; LETTERS.len()];
            for row in group.rows.clone() {
                first[codes[row]].get_or_insert(row);
            }
            let mut slots = [0; LETTERS.len()];
            for (code, start) in first.into_iter().enumerate() {
                if let Some(first) = start {
                    slots[code] = letters.len();
                    letters.push(Letter { section, code, first });
                }
            }
            for row in group.rows.clone() {
                by_row[row] = slots[codes[row]];
            }
        }
        Self { slide: Slide::default(), letters, by_row }
    }

    pub fn step(&self, row: usize, steps: i32) -> Option<usize> {
        let pos = *self.by_row.get(row)? as i64;
        let next = (pos + i64::from(steps)).rem_euclid(self.letters.len() as i64);
        Some(self.letters[next as usize].first)
    }

    pub fn draw(&self, cx: &mut Cx, c: &mut Canvas, row: usize, view: Rect) {
        let k = self.slide.amount();
        if k == 0.0 {
            return;
        }
        let current = self.letters[self.by_row[row]];
        let mut available = [false; LETTERS.len()];
        for letter in self.letters.iter().filter(|l| l.section == current.section) {
            available[letter.code] = true;
        }
        let edge = view.x - 10.0;
        let side = Rect::new(edge - 88.0 * k, view.y, 88.0, view.h);
        c.scope(|c| {
            c.clip(Rect::new(0.0, view.y - 20.0, edge, view.h + 40.0)).fade(k);
            c.rect(side.shift(4.0, 7.0), 1.0, rgba(0, 0.7));
            c.rect(side, 1.0, look::sheet().pattern(Pattern::Hatch(6.0, 0.015)).stroke(2.0, look::LINE));

            // Give the selected initial room for the same oversized poster type
            // as the main menu. Leave gaps in the index visible but subdued.
            let start = usize::from(!available[0]);
            let extra = 46.0;
            let pitch = (side.h - 14.0 - extra) / (LETTERS.len() - start) as f32;
            let mut y = side.y + 7.0;
            for (code, present) in available.into_iter().enumerate().skip(start) {
                let active = code == current.code;
                let height = if active { pitch + extra } else { pitch };
                let center = vec2(side.center().x, y + height * 0.5);
                let letter = &LETTERS[code..=code];
                if active {
                    c.scope(|c| {
                        c.rotate_at(center, -0.055);
                        let r = Rect::centered(center, side.w + 30.0, height * 0.98);
                        // Shorter bristles for a narrower version of the row highlight.
                        let brush = [code as f32, 1.0, 0.30, 0.0];
                        c.shape(ShapeKind::Brush, r.shift(3.0, 4.0), 0.0, brush, rgba(0, 0.72));
                        c.shape(ShapeKind::Brush, r, 0.0, brush, Paint::horizontal(look::PINK, look::PLUM));
                        look::letters(
                            c,
                            &mut cx.fonts,
                            letter,
                            center + vec2(0.0, 21.0),
                            59.0,
                            Align::Center,
                            Color::WHITE,
                        );
                    });
                } else {
                    let (size, ink) = if present { (24.0, look::PAPER) } else { (19.0, rgb(0x615461)) };
                    c.text(
                        &mut cx.fonts,
                        Face::Poster,
                        letter,
                        center + vec2(0.0, size * 0.36),
                        size,
                        Align::Center,
                        ink,
                    );
                }
                y += height;
            }
        });
    }
}

/// The metal rim and pointer match the effects dial on the deck test screen.
pub(super) fn knob(cx: &mut Cx, c: &mut Canvas, at: Vec2, position: f32) {
    c.scope(|c| {
        c.scale_at(at, 1.0 / cx.stretch, 1.0);
        c.circle(at, 20.0, Paint::vertical(rgb(0x39383a), look::INK));
        c.shape(ShapeKind::Metal, Rect::centered(at, 40.0, 40.0), 20.0, [0.82, 0.0, 0.0, 0.0], look::CREAM);
        c.scope(|c| {
            c.rotate_at(at, (position - 0.5) * 1.5 * std::f32::consts::PI);
            c.rect(Rect::new(at.x - 1.5, at.y - 21.0, 3.0, 8.0), 1.0, Color::WHITE);
        });
        c.text(&mut cx.fonts, Face::Poster, "FX", at + vec2(0.0, 6.5), 18.0, Align::Center, Color::WHITE);
    });
}

/// Trackpads and high-resolution wheels can send several fractions of a
/// notch before a whole letter has passed.
#[derive(Default)]
pub(super) struct Wheel(f32);

impl Wheel {
    pub fn scroll(&mut self, notches: f32) -> i32 {
        self.0 -= notches;
        let steps = self.0 as i32;
        self.0 -= steps as f32;
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::songs::sections;

    #[test]
    fn dial_crosses_the_seam_in_both_directions_and_ignores_noise() {
        for sign in [-1.0, 1.0] {
            let mut dial = Dial::default();
            for sample in [0.99, -0.99, 0.997, -0.999, f32::NAN, 0.99] {
                assert_eq!(dial.turn(sign * sample), 0);
            }
            assert_eq!(dial.turn(sign * -0.92), sign as i32);
            assert_eq!(dial.turn(sign * -0.93), 0);
            assert_eq!(dial.turn(sign * 0.98), -(sign as i32));
        }
    }

    #[test]
    fn a_full_turn_counts_the_same_at_different_report_rates() {
        for reports in [8, 128, 1024] {
            let mut dial = Dial::default();
            let steps: i32 =
                (0..=reports).map(|i| dial.turn((2.0 * i as f32 / reports as f32 + 1.0).rem_euclid(2.0) - 1.0)).sum();
            assert_eq!(steps, 26);
        }
    }

    #[test]
    fn wheel_keeps_partial_notches_and_handles_multiple_letters() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.scroll(-0.25), 0);
        assert_eq!(wheel.scroll(-0.75), 1);
        assert_eq!(wheel.scroll(3.0), -3);
    }

    #[test]
    fn empty_library_has_no_jump_target() {
        let a = Alphabet::new(&[], std::iter::empty());
        assert_eq!(a.step(0, 1), None);
        assert_eq!(a.step(0, -1), None);
    }

    #[test]
    fn jumps_skip_empty_letters_and_land_on_the_first_mix() {
        let titles = ["99", " apple", "Apricot", "Echo", "Zebra"];
        let groups = sections(["User songs"; 5].into_iter());
        let a = Alphabet::new(&groups, titles.into_iter().map(String::from));
        assert_eq!(a.step(0, 1), Some(1));
        assert_eq!(a.step(2, 1), Some(3));
        assert_eq!(a.step(3, -1), Some(1));
        assert_eq!(a.step(1, 2), Some(4));
        assert_eq!(a.step(4, 1), Some(0));
    }

    #[test]
    fn each_section_has_its_own_letters_and_wraps_in_both_directions() {
        let groups = sections(["User songs", "DJ Hero", "DJ Hero", "DJ Hero 2", "DJ Hero 2"].into_iter());
        let titles = ["Air", "Air", "Zulu", "Air", "Wave"];
        let a = Alphabet::new(&groups, titles.into_iter().map(String::from));
        for (last, first) in [(0, 1), (2, 3), (4, 0)] {
            assert_eq!(a.step(last, 1), Some(first));
            assert_eq!(a.step(first, -1), Some(last));
        }
    }

    #[test]
    fn another_jump_extends_the_slide_without_restarting_it() {
        let mut slide = Slide::default();
        assert_eq!(slide.amount(), 0.0);
        slide.show();
        slide.tick(0.08);
        assert!((0.0..1.0).contains(&slide.amount()) && slide.amount() > 0.0);
        slide.tick(0.1);
        slide.tick(1.0);
        slide.show();
        slide.tick(0.5);
        assert_eq!(slide.amount(), 1.0);
        for _ in 0..12 {
            slide.tick(0.1);
        }
        assert_eq!(slide.amount(), 0.0);
    }
}
