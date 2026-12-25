//! Score digits and icons, drawn from rounded strokes instead of a font file.

use glam::{Vec2, vec2};

pub const STROKE: f32 = 0.070;

/// Polylines in a box of height 1 (y down), and the advance width.
pub fn glyph(c: char) -> Option<(Vec<Vec<Vec2>>, f32)> {
    let (l, r, t, m, b) = (0.09, 0.51, 0.08, 0.5, 0.92);
    let k = 0.13;
    let p = |pts: &[(f32, f32)]| round(&pts.iter().map(|&(x, y)| vec2(x, y)).collect::<Vec<_>>(), k);
    let closed = |pts: &[(f32, f32)]| {
        // Start in the middle of an edge, so that every corner gets rounded.
        let mid = ((pts[0].0 + pts[1].0) / 2.0, (pts[0].1 + pts[1].1) / 2.0);
        let mut v = vec![mid];
        v.extend_from_slice(&pts[1..]);
        v.extend([pts[0], mid]);
        round(&v.iter().map(|&(x, y)| vec2(x, y)).collect::<Vec<_>>(), k)
    };
    let digit = 0.64;
    Some(match c {
        '0' => (vec![closed(&[(l, t), (r, t), (r, b), (l, b)])], digit),
        '1' => (vec![p(&[(0.14, 0.24), (0.32, t), (0.32, b)])], 0.50),
        '2' => (vec![p(&[(l, 0.24), (l, t), (r, t), (r, 0.44), (l, 0.78), (l, b), (r + 0.01, b)])], digit),
        '3' => (
            vec![
                p(&[(l, 0.22), (l, t), (r, t), (r, m), (0.24, m)]),
                p(&[(0.24, m), (r, m), (r, b), (l, b), (l, 0.78)]),
            ],
            digit,
        ),
        '4' => (vec![p(&[(0.34, t), (0.08, 0.68), (0.55, 0.68)]), vec![vec2(0.41, 0.46), vec2(0.41, b)]], 0.65),
        '5' => (vec![p(&[(r - 0.01, t), (l + 0.02, t), (l, 0.45), (r, 0.45), (r, b), (l, b), (l, 0.79)])], digit),
        '6' => {
            (vec![closed(&[(l, 0.45), (r, 0.45), (r, b), (l, b)]), p(&[(l, 0.6), (l, t), (r, t), (r, 0.22)])], digit)
        }
        '7' => (vec![p(&[(l, t), (r + 0.01, t), (0.22, b)])], 0.55),
        '8' => (
            vec![
                closed(&[(l + 0.01, t), (r - 0.01, t), (r - 0.01, m), (l + 0.01, m)]),
                closed(&[(l, m), (r, m), (r, b), (l, b)]),
            ],
            digit,
        ),
        '9' => {
            (vec![closed(&[(l, t), (r, t), (r, 0.55), (l, 0.55)]), p(&[(r, 0.4), (r, b), (l, b), (l, 0.78)])], digit)
        }
        'x' => (vec![vec![vec2(0.09, 0.46), vec2(0.44, 0.9)], vec![vec2(0.44, 0.46), vec2(0.09, 0.9)]], 0.54),
        ',' => (vec![vec![vec2(0.12, 0.88), vec2(0.08, 1.02)]], 0.22),
        '.' => (vec![vec![vec2(0.1, 0.91), vec2(0.101, 0.91)]], 0.2),
        '%' => (
            vec![
                vec![vec2(0.5, 0.12), vec2(0.12, 0.88)],
                closed(&[(0.07, 0.1), (0.25, 0.1), (0.25, 0.36), (0.07, 0.36)]),
                closed(&[(0.37, 0.64), (0.55, 0.64), (0.55, 0.9), (0.37, 0.9)]),
            ],
            0.64,
        ),
        ' ' => (vec![], 0.3),
        SCRATCH => (
            vec![
                vec![vec2(0.06, 0.4), vec2(0.4, 0.14), vec2(0.4, 0.86)],
                vec![vec2(0.62, 0.14), vec2(0.62, 0.86), vec2(0.96, 0.6)],
            ],
            1.02,
        ),
        SCRATCH_UP => (
            vec![vec![vec2(0.16, 0.46), vec2(0.5, 0.14), vec2(0.84, 0.46)], vec![vec2(0.5, 0.14), vec2(0.5, 0.88)]],
            1.0,
        ),
        SCRATCH_DOWN => (
            vec![vec![vec2(0.16, 0.54), vec2(0.5, 0.86), vec2(0.84, 0.54)], vec![vec2(0.5, 0.86), vec2(0.5, 0.12)]],
            1.0,
        ),
        SWAP => (
            vec![
                vec![vec2(0.1, 0.4), vec2(0.9, 0.4), vec2(0.68, 0.2)],
                vec![vec2(0.9, 0.62), vec2(0.1, 0.62), vec2(0.32, 0.82)],
            ],
            1.0,
        ),
        _ => return None,
    })
}

/// Icons, in Unicode's private-use area.
pub const SCRATCH: char = '\u{e000}';
pub const SCRATCH_UP: char = '\u{e001}';
pub const SCRATCH_DOWN: char = '\u{e002}';
pub const SWAP: char = '\u{e003}';

/// Rounds the corners of a polyline, except its ends.
fn round(pts: &[Vec2], radius: f32) -> Vec<Vec2> {
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let r = radius.min((b - a).length() * 0.5).min((c - b).length() * 0.5);
        let (p, q) = (b + (a - b).normalize_or_zero() * r, b + (c - b).normalize_or_zero() * r);
        out.extend((0..=6).map(|i| {
            let t = i as f32 / 6.0;
            p.lerp(b, t).lerp(b.lerp(q, t), t)
        }));
    }
    out.push(pts[pts.len() - 1]);
    out
}
