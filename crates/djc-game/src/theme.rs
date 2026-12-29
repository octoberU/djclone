//! Fonts, colors and text styles for every screen, and the plain look of the pause screen after the reference: black
//! columns, gray headings and lime tags.

use djc_ui::{Align, Canvas, Color, Face, Fonts, Paint, Rect, ShapeKind, Vec2, rgb, rgba, vec2};
use std::path::Path;

pub const LIME: Color = rgb(0xd8dc1e);
pub const ORANGE: Color = rgb(0xad3105);
pub const TEXT: Color = rgb(0xe8e8e6);
pub const MUTED: Color = rgb(0x8c8c8c);
pub const INK: Color = rgb(0x1a1a14);
pub const GREEN: Color = rgb(0x2fc244);
pub const RED: Color = rgb(0xe0301e);
pub const BLUE: Color = rgb(0x2a9df0);

/// Blue scoreboard digits.
pub fn digits() -> Paint {
    Paint::vertical(rgb(0x5cc0ff), rgb(0x2460f0))
        .stroke(1.2, rgb(0x1a5ae0))
        .shadow(2.0, 3.0, 3.0, rgba(0, 0.9))
        .glow(8.0, rgba(0x1f6cff, 0.3))
}

/// Loads the menu fonts. `assets/fonts/bold.ttf`, `regular.ttf` and `poster.ttf` win over the Windows ones.
pub fn fonts(root: &Path) -> anyhow::Result<Fonts> {
    let system = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:/Windows".into())).join("Fonts");
    let pick = |own: &str, names: &[&str]| {
        let files = std::iter::once(root.join("assets/fonts").join(own)).chain(names.iter().map(|n| system.join(n)));
        files
            .into_iter()
            .find_map(|f| std::fs::read(f).ok())
            .ok_or_else(|| anyhow::anyhow!("no usable font found; put one at assets/fonts/{own}"))
    };
    let bold = pick("bold.ttf", &["trebucbd.ttf", "corbelb.ttf", "segoeuib.ttf", "arialbd.ttf"])?;
    let regular = pick("regular.ttf", &["trebuc.ttf", "corbel.ttf", "segoeui.ttf", "arial.ttf"])?;
    let poster = pick("poster.ttf", &["impact.ttf", "bahnschrift.ttf", "trebucbd.ttf", "arialbd.ttf"])?;
    // For Japanese, Chinese and Korean.
    let own = root.join("assets/fonts/fallback.ttf");
    let fallback = move || {
        std::iter::once(own.clone())
            .chain(["YuGothB.ttc", "meiryob.ttc", "msgothic.ttc", "msyhbd.ttc", "malgunbd.ttf"].map(|n| system.join(n)))
            .find_map(|f| std::fs::read(f).ok())
    };
    Fonts::new(&bold, &regular, &poster, Some(Box::new(fallback)))
        .map_err(|e| anyhow::anyhow!("font could not be read: {e}"))
}

pub fn label(c: &mut Canvas, fonts: &mut Fonts, text: &str, at: Vec2, size: f32, align: Align, color: Color) -> f32 {
    c.text(fonts, Face::Bold, text, at, size, align, Paint::from(color).shadow(1.5, 2.5, 3.0, rgba(0, 0.6)))
}

/// Lime tag with dark text. Returns its width.
pub fn tag(c: &mut Canvas, fonts: &mut Fonts, text: &str, at: Vec2, size: f32) -> f32 {
    let w = fonts.width(Face::Bold, text, size) + size * 0.8;
    c.rect(Rect::new(at.x, at.y, w, size * 1.25), 0.0, LIME);
    c.text(fonts, Face::Bold, text, vec2(at.x + size * 0.4, at.y + size * 0.96), size, Align::Left, INK);
    w
}

/// What the buttons do, ending where a column does. Hints are (label, deck button color, key). Returns where they
/// start.
pub fn hints(c: &mut Canvas, fonts: &mut Fonts, controller: bool, hints: &[(&str, Color, &str)]) -> f32 {
    const PILL: f32 = 42.0;
    const TEXT_SIZE: f32 = 30.0;
    const KEY_SIZE: f32 = 19.0;
    let y = 1057.0;
    let key_width = |fonts: &mut Fonts, key: &str| (fonts.width(Face::Bold, key, KEY_SIZE) + 16.0).max(28.0);
    let total: f32 = hints
        .iter()
        .map(|(text, _, key)| {
            fonts.width(Face::Bold, text, TEXT_SIZE) + if controller { PILL } else { key_width(fonts, key) } + 48.0
        })
        .sum();
    let start = 1690.0 - total;
    let mut pen = start;
    for (text, color, key) in hints {
        pen += c.text(
            fonts,
            Face::Bold,
            text,
            vec2(pen, y + 11.0),
            TEXT_SIZE,
            Align::Left,
            Paint::from(TEXT).shadow(1.0, 2.0, 2.0, rgba(0, 0.6)),
        ) + 12.0;
        if controller {
            let pill = Rect::new(pen, y - 12.0, PILL, 24.0);
            c.rect(
                pill,
                12.0,
                Paint::vertical(color.mix(Color::WHITE, 0.35), color.scale(0.75))
                    .stroke(2.0, rgba(0xffffff, 0.7))
                    .shadow(0.0, 2.0, 4.0, rgba(0, 0.6)),
            );
            pen += PILL;
        } else {
            let kw = key_width(fonts, key);
            c.rect(Rect::new(pen, y - 14.0, kw, 28.0), 6.0, Paint::from(rgb(0x121212)).stroke(2.0, rgb(0x9a9a9a)));
            c.text(fonts, Face::Bold, key, vec2(pen + kw / 2.0, y + 7.0), KEY_SIZE, Align::Center, TEXT);
            pen += kw;
        }
        pen += 36.0;
    }
    start
}

pub fn difficulty(d: djc_core::Difficulty) -> Color {
    use djc_core::Difficulty::*;
    match d {
        Easy => GREEN,
        Medium => BLUE,
        Hard => rgb(0xf08a18),
        Expert => RED,
    }
}

/// A spinning record seen from above. `stretch` keeps it round on screens that stretch the layout.
pub fn record(c: &mut Canvas, at: Vec2, r: f32, angle: f32, stretch: f32, label: Color) {
    c.scope(|c| {
        c.scale_at(at, 1.0 / stretch, 1.0);
        c.circle(at, r - 1.0, Paint::from(rgb(0x040404)).shadow(0.0, 14.0, 50.0, rgba(0, 0.9)));
        c.shape(
            ShapeKind::Record,
            Rect::centered(at, 2.0 * r, 2.0 * r),
            r,
            [angle.rem_euclid(std::f32::consts::TAU), 0.0, 0.0, 0.0],
            label,
        );
    });
}

/// Shrinks text to fit a width, down to size `least`, then cuts off its end. Returns the text and its size.
pub fn shrink(fonts: &mut Fonts, face: Face, text: &str, size: f32, least: f32, room: f32) -> (String, f32) {
    let w = fonts.width(face, text, size);
    let size = if w > room { (size * room / w).max(least) } else { size };
    (fonts.fit(face, text, size, room), size)
}

/// `12345` to `12,345`.
pub fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_grouped() {
        assert_eq!([0, 999, 1000, 1234567].map(super::thousands), ["0", "999", "1,000", "1,234,567"]);
    }
}
