//! Text rendering with signed distance fields. One atlas entry per glyph is enough for any size and perspective, and
//! also gives outlines, glows and shadows.

use crate::stroke_font;
use glam::{Vec2, vec2};
use std::collections::HashMap;

pub const ATLAS_SIZE: u32 = 3072;
/// Pixels per em in the atlas.
const EM: f32 = 72.0;
/// How far the distance field reaches past the outline, in atlas pixels.
pub(crate) const SPREAD: f32 = 16.0;
const OVERSAMPLE: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Bold,
    Regular,
    /// Condensed, heavy display face.
    Poster,
    /// Score digits and icons, drawn from strokes.
    Digits,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    /// Rectangle in the atlas in pixels: x, y, w, h.
    pub atlas: [f32; 4],
    /// Offset of the top left corner from the pen on the baseline, in ems.
    pub offset: Vec2,
    pub advance: f32,
}

/// A rendered glyph, not in the atlas yet.
struct Field {
    size: (usize, usize),
    /// One byte per pixel: 128 is the outline, 255 is `SPREAD` pixels inside.
    pixels: Vec<u8>,
    origin: Vec2,
    advance: f32,
}

/// Loads a font file on demand.
pub type FontSource = Box<dyn Fn() -> Option<Vec<u8>> + Send>;

pub struct Fonts {
    outlines: Vec<fontdue::Font>,
    /// Large font for scripts the main ones lack. Loaded on first use, because it is slow.
    fallback: Option<FontSource>,
    glyphs: HashMap<(Face, char), Glyph>,
    pub atlas: Vec<u8>,
    /// The atlas changed and has to be uploaded.
    pub dirty: bool,
    full: bool,
    pen: (u32, u32, u32),
}

const SETTINGS: fontdue::FontSettings =
    fontdue::FontSettings { collection_index: 0, scale: EM * OVERSAMPLE as f32, load_substitutions: false };

impl Fonts {
    pub fn new(bold: &[u8], regular: &[u8], poster: &[u8], fallback: Option<FontSource>) -> Result<Self, &'static str> {
        let load = |b: &[u8]| fontdue::Font::from_bytes(b, SETTINGS);
        Ok(Self {
            outlines: vec![load(bold)?, load(regular)?, load(poster)?],
            fallback,
            glyphs: HashMap::new(),
            atlas: vec![0; (ATLAS_SIZE * ATLAS_SIZE) as usize],
            dirty: true,
            full: false,
            pen: (1, 1, 0),
        })
    }

    /// Starts over if the atlas ran full. Call between frames, since shapes refer to places in the atlas.
    pub fn recycle(&mut self) {
        if std::mem::take(&mut self.full) {
            self.glyphs.clear();
            self.atlas.fill(0);
            self.pen = (1, 1, 0);
            self.dirty = true;
        }
    }

    /// Renders glyphs in advance on all cores. One takes milliseconds, which would be a visible hitch during a song.
    pub fn prepare(&mut self, text: &str) {
        let mut wanted: Vec<(Face, char)> = [Face::Bold, Face::Regular, Face::Poster, Face::Digits]
            .into_iter()
            .flat_map(|f| text.chars().map(move |c| (f, c)))
            .filter(|(f, c)| {
                !c.is_control()
                    && !self.glyphs.contains_key(&(*f, *c))
                    && (*f != Face::Digits || stroke_font::glyph(*c).is_some())
            })
            .collect();
        wanted.sort_by_key(|(f, c)| (*f as u8, *c));
        wanted.dedup();
        if wanted.iter().any(|(_, c)| self.missing(*c)) {
            self.load_fallback();
        }
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
        let outlines = &self.outlines;
        let made: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = wanted
                .chunks(wanted.len().div_ceil(threads).max(1))
                .map(|part| {
                    s.spawn(move || part.iter().map(|&(f, c)| ((f, c), make(outlines, f, c))).collect::<Vec<_>>())
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().expect("glyph thread panicked")).collect()
        });
        for (key, field) in made {
            let g = self.add(field);
            self.glyphs.insert(key, g);
        }
    }

    fn missing(&self, c: char) -> bool {
        !c.is_whitespace()
            && stroke_font::glyph(c).is_none()
            && self.outlines.iter().all(|f| f.lookup_glyph_index(c) == 0)
    }

    fn load_fallback(&mut self) {
        let font =
            self.fallback.take().and_then(|read| read()).and_then(|b| fontdue::Font::from_bytes(b, SETTINGS).ok());
        self.outlines.extend(font);
    }

    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (mut x, mut y, mut row) = self.pen;
        if x + w + 1 > ATLAS_SIZE {
            (x, y, row) = (1, y + row + 1, 0);
        }
        if y + h + 1 > ATLAS_SIZE {
            return None;
        }
        self.pen = (x + w + 1, y, row.max(h));
        Some((x, y))
    }

    pub(crate) fn glyph(&mut self, face: Face, c: char) -> Glyph {
        if let Some(g) = self.glyphs.get(&(face, c)) {
            return *g;
        }
        if self.missing(c) {
            self.load_fallback();
        }
        let field = make(&self.outlines, face, c);
        let g = self.add(field);
        self.glyphs.insert((face, c), g);
        g
    }

    fn add(&mut self, f: Field) -> Glyph {
        let blank = Glyph { atlas: [0.0; 4], offset: Vec2::ZERO, advance: f.advance };
        if f.pixels.is_empty() {
            return blank;
        }
        let (w, h) = f.size;
        let Some((x, y)) = self.place(w as u32, h as u32) else {
            // It holds about a thousand glyphs. Blank for one frame, see `recycle`.
            self.full = true;
            return blank;
        };
        for (row, line) in f.pixels.chunks_exact(w).enumerate() {
            self.atlas[(y as usize + row) * ATLAS_SIZE as usize + x as usize..][..w].copy_from_slice(line);
        }
        self.dirty = true;
        Glyph { atlas: [x as f32, y as f32, w as f32, h as f32], offset: f.origin / EM, advance: f.advance }
    }

    pub fn width(&mut self, face: Face, text: &str, size: f32) -> f32 {
        let mut w = 0.0;
        let mut prev = None;
        for c in text.chars() {
            w += self.kern(face, prev, c) + self.glyph(face, c).advance;
            prev = Some(c);
        }
        w * size
    }

    /// Byte position of the letter boundary nearest to `x`.
    pub fn nearest(&mut self, face: Face, text: &str, size: f32, x: f32) -> usize {
        let ends = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect::<Vec<_>>();
        ends.into_iter()
            .map(|i| (i, (self.width(face, &text[..i], size) - x).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |b| b.0)
    }

    pub(crate) fn kern(&self, face: Face, prev: Option<char>, c: char) -> f32 {
        let font = match face {
            Face::Bold => 0,
            Face::Regular => 1,
            Face::Poster => 2,
            Face::Digits => return 0.0,
        };
        prev.and_then(|p| self.outlines[font].horizontal_kern(p, c, EM)).unwrap_or(0.0) / EM
    }

    /// Shortens text with an ellipsis to fit `max`.
    pub fn fit(&mut self, face: Face, text: &str, size: f32, max: f32) -> String {
        if self.width(face, text, size) <= max {
            return text.into();
        }
        let dots = self.glyph(face, '…').advance;
        let mut keep = (dots * size <= max).then_some(0);
        let (mut w, mut prev) = (0.0, None);
        for (i, c) in text.char_indices() {
            w += self.kern(face, prev, c) + self.glyph(face, c).advance;
            prev = Some(c);
            if !c.is_whitespace() && (w + self.kern(face, prev, '…') + dots) * size <= max {
                keep = Some(i + c.len_utf8());
            } else if w * size > max {
                break;
            }
        }
        keep.map_or_else(String::new, |end| text[..end].to_owned() + "…")
    }

    /// Splits text at spaces into lines no wider than `max`.
    pub fn wrap(&mut self, face: Face, text: &str, size: f32, max: f32) -> Vec<String> {
        let mut lines: Vec<String> = vec![];
        for word in text.split_whitespace() {
            if let Some(last) = lines.last_mut() {
                let joined = format!("{last} {word}");
                if self.width(face, &joined, size) <= max {
                    *last = joined;
                    continue;
                }
            }
            lines.push(self.fit(face, word, size, max));
        }
        lines
    }
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn make(outlines: &[fontdue::Font], face: Face, c: char) -> Field {
    if face == Face::Digits
        && let Some((lines, advance)) = stroke_font::glyph(c)
    {
        return strokes(&lines, advance);
    }
    let own = match face {
        Face::Regular => 1,
        Face::Poster => 2,
        _ => 0,
    };
    // Its own font first, then any other that has the glyph.
    let order = std::iter::once(own).chain(0..outlines.len());
    let font = order.into_iter().find(|&i| outlines[i].lookup_glyph_index(c) != 0).unwrap_or(own);
    outline(&outlines[font], c)
}

fn field(w: usize, h: usize, origin: Vec2, advance: f32, distance: impl Fn(usize, usize) -> f32) -> Field {
    let byte = |d: f32| ((0.5 + 0.5 * d / SPREAD).clamp(0.0, 1.0) * 255.0).round() as u8;
    Field { size: (w, h), pixels: (0..w * h).map(|i| byte(distance(i % w, i / w))).collect(), origin, advance }
}

fn outline(f: &fontdue::Font, c: char) -> Field {
    let (m, bitmap) = f.rasterize(c, EM * OVERSAMPLE as f32);
    let advance = m.advance_width / (EM * OVERSAMPLE as f32);
    if m.width == 0 || m.height == 0 {
        return Field { size: (0, 0), pixels: vec![], origin: Vec2::ZERO, advance };
    }
    let pad = SPREAD as usize;
    let (w, h) = (m.width.div_ceil(OVERSAMPLE) + 2 * pad, m.height.div_ceil(OVERSAMPLE) + 2 * pad);
    let (bw, bh) = (w * OVERSAMPLE, h * OVERSAMPLE);
    let mut cover = vec![0u8; bw * bh];
    for row in 0..m.height {
        cover[(row + pad * OVERSAMPLE) * bw + pad * OVERSAMPLE..][..m.width]
            .copy_from_slice(&bitmap[row * m.width..][..m.width]);
    }
    let outside = distance_transform(&cover, bw, bh, |v| v >= 128);
    let inside = distance_transform(&cover, bw, bh, |v| v < 128);
    let origin = vec2(
        m.xmin as f32 / OVERSAMPLE as f32 - SPREAD,
        -(m.ymin as f32 + m.height as f32) / OVERSAMPLE as f32 - SPREAD,
    );
    field(w, h, origin, advance, |x, y| {
        let mut sum = 0.0;
        for j in 0..OVERSAMPLE {
            for i in 0..OVERSAMPLE {
                let k = (y * OVERSAMPLE + j) * bw + x * OVERSAMPLE + i;
                sum += inside[k].sqrt() - outside[k].sqrt();
            }
        }
        sum / (OVERSAMPLE * OVERSAMPLE * OVERSAMPLE) as f32
    })
}

fn strokes(lines: &[Vec<Vec2>], advance: f32) -> Field {
    // One em is the full height of a digit, which sits on the baseline.
    let (w, h) = ((advance * EM + 2.0 * SPREAD).ceil() as usize, (1.06 * EM + 2.0 * SPREAD).ceil() as usize);
    let lines: Vec<_> = lines.iter().map(|l| l.iter().map(|&p| p * EM + SPREAD).collect::<Vec<_>>()).collect();
    field(w, h, vec2(-SPREAD, -EM - SPREAD), advance, |x, y| {
        let p = vec2(x as f32 + 0.5, y as f32 + 0.5);
        let d = lines
            .iter()
            .flat_map(|l| l.windows(2))
            .map(|s| segment_distance(p, s[0], s[1]))
            .fold(f32::INFINITY, f32::min);
        (stroke_font::STROKE * EM - d).max(-SPREAD)
    })
}

/// Squared distance from every pixel to the nearest one that passes `hit` (Felzenszwalb and Huttenlocher).
fn distance_transform(src: &[u8], w: usize, h: usize, hit: impl Fn(u8) -> bool) -> Vec<f32> {
    const FAR: f32 = 1e12;
    fn pass(f: &[f32], out: &mut [f32], v: &mut [usize], z: &mut [f32]) {
        let n = f.len();
        let mut k = 0;
        (v[0], z[0], z[1]) = (0, -FAR, FAR);
        for q in 1..n {
            loop {
                let p = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                k += 1;
                (v[k], z[k], z[k + 1]) = (q, s.max(-FAR), FAR);
                break;
            }
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            *o = d * d + f[v[k]];
        }
    }
    let n = w.max(h);
    let (mut v, mut z) = (vec![0; n + 1], vec![0.0; n + 2]);
    let mut grid: Vec<f32> = src.iter().map(|&p| if hit(p) { 0.0 } else { 1e8 }).collect();
    let (mut col, mut out) = (vec![0.0; h], vec![0.0; n]);
    for x in 0..w {
        (0..h).for_each(|y| col[y] = grid[y * w + x]);
        pass(&col, &mut out[..h], &mut v, &mut z);
        (0..h).for_each(|y| grid[y * w + x] = out[y]);
    }
    for row in grid.chunks_exact_mut(w) {
        pass(row, &mut out[..w], &mut v, &mut z);
        row.copy_from_slice(&out[..w]);
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_transform_matches_brute_force() {
        let (w, h) = (23, 17);
        let src: Vec<u8> = (0..w * h).map(|i| if (i * 7919) % 31 == 0 { 255 } else { 0 }).collect();
        let got = distance_transform(&src, w, h, |v| v > 128);
        for y in 0..h {
            for x in 0..w {
                let want = (0..w * h)
                    .filter(|&i| src[i] > 128)
                    .map(|i| ((i % w) as f32 - x as f32).powi(2) + ((i / w) as f32 - y as f32).powi(2))
                    .fold(f32::INFINITY, f32::min);
                assert_eq!(got[y * w + x], want, "{x},{y}");
            }
        }
    }

    #[test]
    fn text_is_cut_at_the_last_letter_that_fits() {
        let Some(font) = std::fs::read("C:/Windows/Fonts/trebuc.ttf").ok() else { return };
        let mut fonts = Fonts::new(&font, &font, &font, None).unwrap();
        let text = "One  word, and AV another";
        let full = fonts.width(Face::Regular, text, 30.0);
        assert_eq!(fonts.fit(Face::Regular, text, 30.0, full), text);
        for max in 0..full as usize {
            let max = max as f32;
            let ends = text.char_indices().map(|(i, _)| i).rev();
            let mut cuts = ends.map(|i| text[..i].trim_end().to_owned() + "…");
            let want = cuts.find(|s| fonts.width(Face::Regular, s, 30.0) <= max).unwrap_or_default();
            assert_eq!(fonts.fit(Face::Regular, text, 30.0, max), want, "{max}");
        }
        // A title this long would freeze the game if every length was measured.
        assert!(fonts.fit(Face::Regular, &"word ".repeat(1_000_000), 30.0, 500.0).len() < 100);
    }

    /// Prepared glyphs equal those made on demand, and missing letters use the fallback.
    #[test]
    fn preparing_ahead_changes_nothing() {
        let windir = std::env::var("WINDIR").unwrap_or("C:/Windows".into());
        let read = move |n: &str| std::fs::read(format!("{windir}/Fonts/{n}")).ok();
        let (Some(main), Some(_)) = (read("trebuc.ttf"), read("msgothic.ttc")) else { return };
        let fonts = || {
            let read = read.clone();
            Fonts::new(&main, &main, &main, Some(Box::new(move || read("msgothic.ttc")))).unwrap()
        };
        let (mut a, mut b) = (fonts(), fonts());
        a.prepare("Ab か");
        for c in "Ab か".chars() {
            let (x, y) = (a.glyph(Face::Bold, c), b.glyph(Face::Bold, c));
            assert_eq!(
                (x.offset, x.advance, x.atlas[2], x.atlas[3]),
                (y.offset, y.advance, y.atlas[2], y.atlas[3]),
                "{c}"
            );
        }
        assert_eq!(a.outlines.len(), 4);
        a.dirty = false;
        a.glyph(Face::Regular, 'か');
        assert!(!a.dirty, "already prepared");
    }

    #[test]
    fn every_digit_exists() {
        assert!(
            "0123456789x,.% "
                .chars()
                .chain([stroke_font::SCRATCH, stroke_font::SWAP])
                .all(|c| stroke_font::glyph(c).is_some())
        );
    }
}
