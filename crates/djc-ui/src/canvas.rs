//! The draw list. Shapes are drawn in order and evaluated per pixel by one shader.

use crate::font::{Align, Face, Fonts, SPREAD};
use crate::{ATLAS_SIZE, Color, Stage};
use glam::{Mat3, Vec2, Vec3, vec2, vec3};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn centered(c: Vec2, w: f32, h: f32) -> Self {
        Self::new(c.x - w / 2.0, c.y - h / 2.0, w, h)
    }
    pub fn center(self) -> Vec2 {
        vec2(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn contains(self, p: Vec2) -> bool {
        (self.x..self.right()).contains(&p.x) && (self.y..self.bottom()).contains(&p.y)
    }
    /// Grows by `d` on every side, or shrinks if negative.
    pub fn grow(self, d: f32) -> Self {
        Self::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
    pub fn shift(self, x: f32, y: f32) -> Self {
        Self { x: self.x + x, y: self.y + y, ..self }
    }
}

/// Shape type for the shader. The numbers match `canvas.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ShapeKind {
    Rect = 0,
    Glyph = 1,
    /// `k`: start turn, sweep in turns, thickness.
    Arc = 2,
    Star = 3,
    /// Triangle pointing right.
    Triangle = 4,
    /// Soft round light.
    Glow = 5,
    /// Part of a highway lane, see [`Beam`].
    Beam = 6,
    /// Record surface. Local coordinates are radius and angle. `k`: rotation of the strobe dots, of the grooves.
    Vinyl = 7,
    /// Brushed metal ring. `k`: inner radius fraction.
    Metal = 8,
    /// Ink splatter. `k`: seed.
    Splat = 10,
    /// Record seen from above, with a label in the fill color. `k`: rotation.
    Record = 11,
    /// Box with separate corner radii. `k`: top left, top right, bottom right, bottom left.
    Corners = 12,
    /// Glass box with rising light, from the first fill color to the second. `k`: time, strength of the light.
    Glass = 13,
    /// Artwork tinted by the fill. `k`: number (see [`Print`]), 1 for only its outline, wear.
    Print = 14,
    /// Generated record sleeve. `k`: seed.
    Sleeve = 15,
    /// Brush stroke from left to right. `k`: seed, how far it has been drawn, roughness.
    Brush = 16,
    /// Fire along an edge. Local x goes from the edge at 0 to the tips at 1, y along it. `k`: time, strength.
    Flame = 17,
}

/// Artwork that `djc-gfx` paints at startup. A poster has a background and a cut-out in front of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Print {
    Back(u8),
    Front(u8),
    Logo,
}

/// Number of posters.
pub const POSTERS: u8 = 6;

impl Print {
    fn number(self) -> f32 {
        match self {
            Print::Back(i) => i as f32,
            Print::Front(i) => (i + POSTERS) as f32,
            Print::Logo => -1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Fill {
    Solid(Color),
    /// From the first color to the second along an angle in radians (0 is left to right).
    Linear(Color, Color, f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Pattern {
    #[default]
    None,
    /// Diagonal pinstripes: pitch, strength (positive lightens, negative darkens).
    Hatch(f32, f32),
    /// Woven carbon fibre: pitch, strength.
    Carbon(f32, f32),
}

/// Style of a shape. Glow is additive.
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub fill: Fill,
    pub stroke: (f32, Color),
    pub glow: (f32, Color),
    pub shadow: Option<(Vec2, f32, Color)>,
    /// Width of the blurred edge.
    pub soft: f32,
    pub additive: bool,
    pub pattern: Pattern,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            fill: Fill::Solid(Color::WHITE),
            stroke: (0.0, Color::CLEAR),
            glow: (0.0, Color::CLEAR),
            shadow: None,
            soft: 0.0,
            additive: false,
            pattern: Pattern::None,
        }
    }
}

impl From<Color> for Paint {
    fn from(c: Color) -> Self {
        Self { fill: Fill::Solid(c), ..Default::default() }
    }
}

impl Paint {
    pub fn vertical(top: Color, bottom: Color) -> Self {
        Self { fill: Fill::Linear(top, bottom, std::f32::consts::FRAC_PI_2), ..Default::default() }
    }
    pub fn horizontal(left: Color, right: Color) -> Self {
        Self { fill: Fill::Linear(left, right, 0.0), ..Default::default() }
    }
    pub fn none() -> Self {
        Color::CLEAR.into()
    }
    pub fn stroke(self, width: f32, color: Color) -> Self {
        Self { stroke: (width, color), ..self }
    }
    pub fn glow(self, radius: f32, color: Color) -> Self {
        Self { glow: (radius, color), ..self }
    }
    pub fn shadow(self, x: f32, y: f32, blur: f32, color: Color) -> Self {
        Self { shadow: Some((vec2(x, y), blur, color)), ..self }
    }
    pub fn soft(self, soft: f32) -> Self {
        Self { soft, ..self }
    }
    pub fn additive(self) -> Self {
        Self { additive: true, ..self }
    }
    pub fn pattern(self, pattern: Pattern) -> Self {
        Self { pattern, ..self }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// Homogeneous canvas position; the screen position is `xy / z`.
    pub pos: [f32; 3],
    pub local: [f32; 2],
    pub alpha: f32,
    pub shape: u32,
    /// Position in the space the clip was set in.
    pub place: [f32; 2],
}

/// Per-shape parameters, read by the shader from a storage buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Shape {
    pub half: [f32; 2],
    pub radius: f32,
    pub kind: u32,
    pub fill0: [f32; 4],
    pub fill1: [f32; 4],
    /// Gradient direction, scale and offset.
    pub grad: [f32; 4],
    pub stroke: [f32; 4],
    pub glow: [f32; 4],
    /// Stroke width, glow radius, softness, additive.
    pub params: [f32; 4],
    /// Pattern id, pitch, strength, glyph units per distance step.
    pub pattern: [f32; 4],
    pub k: [f32; 4],
    pub atlas: [f32; 4],
    pub clip: [f32; 4],
}

/// Part of a highway lane with at most one joint: a step sideways, or a spike there and back.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beam {
    /// Its place across below and above the joint, where the joint is, and half its depth. No joint if that is 0.
    pub joint: [f32; 4],
    pub spike: bool,
    /// Where the lane is heard, with round ends.
    pub lit: (f32, f32),
    /// Position and length of a flash of light.
    pub pulse: Option<(f32, f32)>,
    /// The part split open by an effect.
    pub open: Option<(f32, f32)>,
    /// Whether it has a bright outline.
    pub outline: bool,
    /// Distortion next to the knob after a mistake: a clock, how strong it is from 0 to 1, how far up it reaches.
    pub shake: [f32; 3],
}

#[derive(Clone, Copy)]
struct State {
    m: Mat3,
    alpha: f32,
    clip: [f32; 4],
    /// Canvas space to the space the clip was set in, so a clip follows a panel in perspective.
    frame: Option<Mat3>,
    /// The canvas is mirrored, so text has to be flipped back.
    mirrored: bool,
}

const NO_CLIP: [f32; 4] = [-1e6, -1e6, 1e6, 1e6];

impl State {
    const START: Self = Self { m: Mat3::IDENTITY, alpha: 1.0, clip: NO_CLIP, frame: None, mirrored: false };
}

pub struct Canvas {
    pub size: Vec2,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub shapes: Vec<Shape>,
    /// 3D scene behind everything else.
    pub stage: Option<Stage>,
    state: State,
    stack: Vec<State>,
}

impl Canvas {
    pub fn new(size: Vec2) -> Self {
        Self {
            size,
            vertices: vec![],
            indices: vec![],
            shapes: vec![],
            stage: None,
            state: State::START,
            stack: vec![],
        }
    }

    /// Clears the list for the next frame, keeping its memory.
    pub fn reset(&mut self, size: Vec2) {
        self.size = size;
        self.vertices.clear();
        self.indices.clear();
        self.shapes.clear();
        self.stack.clear();
        self.stage = None;
        self.state = State::START;
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, self.size.x, self.size.y)
    }

    /// Runs `draw`, then restores transform, opacity and clip.
    pub fn scope(&mut self, draw: impl FnOnce(&mut Self)) {
        self.stack.push(self.state);
        draw(self);
        self.state = self.stack.pop().expect("unbalanced canvas scope");
    }

    pub fn transform(&mut self, m: Mat3) -> &mut Self {
        self.state.m *= m;
        self
    }
    pub fn translate(&mut self, x: f32, y: f32) -> &mut Self {
        self.transform(Mat3::from_translation(vec2(x, y)))
    }
    pub fn scale_at(&mut self, p: Vec2, sx: f32, sy: f32) -> &mut Self {
        self.transform(Mat3::from_translation(p) * Mat3::from_scale(vec2(sx, sy)) * Mat3::from_translation(-p))
    }
    /// Mirrors the canvas horizontally. Text stays readable, in the mirrored place. Icons are mirrored.
    pub fn mirror(&mut self) -> &mut Self {
        self.state.mirrored ^= true;
        self.scale_at(vec2(self.size.x / 2.0, 0.0), -1.0, 1.0)
    }
    pub fn rotate_at(&mut self, p: Vec2, angle: f32) -> &mut Self {
        self.transform(Mat3::from_translation(p) * Mat3::from_angle(angle) * Mat3::from_translation(-p))
    }
    pub fn fade(&mut self, alpha: f32) -> &mut Self {
        self.state.alpha *= alpha.clamp(0.0, 1.0);
        self
    }
    /// Clips to a rectangle in the current space, which may be tilted. A nested clip may be moved and scaled against
    /// the outer one, but not rotated.
    pub fn clip(&mut self, r: Rect) -> &mut Self {
        let mut c = self.state.clip;
        if let Some(frame) = self.state.frame {
            let back = (frame * self.state.m).inverse();
            let point = |x: f32, y: f32| {
                let q = back * vec3(x, y, 1.0);
                q.truncate() / q.z
            };
            let (a, b) = (point(c[0], c[1]), point(c[2], c[3]));
            c = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
        }
        self.state.frame = Some(self.state.m.inverse());
        self.state.clip = [c[0].max(r.x), c[1].max(r.y), c[2].min(r.right()), c[3].min(r.bottom())];
        self
    }

    /// Tilts what is drawn next about `pivot`, like a panel in 3D. `yaw` moves its right side away from the viewer,
    /// `pitch` its top, and `near` moves all of it closer. Radians and canvas units.
    pub fn tilt(&mut self, pivot: Vec2, yaw: f32, pitch: f32, near: f32) -> &mut Self {
        self.transform(tilted(pivot, yaw, pitch, near))
    }

    /// Converts a canvas position to the current space.
    pub fn within(&self, canvas: Vec2) -> Vec2 {
        let q = self.state.m.inverse() * canvas.extend(1.0);
        q.truncate() / q.z
    }

    /// Draws below everything recorded since the canvas had `from` vertices.
    pub fn beneath(&mut self, from: usize, draw: impl FnOnce(&mut Self)) {
        // Only the order of the indices matters, so rotate the new ones into place.
        let at = self.indices.iter().rposition(|&i| (i as usize) < from).map_or(0, |i| i + 1);
        let end = self.indices.len();
        draw(self);
        let new = self.indices.len() - end;
        self.indices[at..].rotate_right(new);
    }

    /// `flat` draws only the outline, in one color.
    pub fn print(&mut self, print: Print, r: Rect, flat: bool, paint: impl Into<Paint>) {
        self.shape(ShapeKind::Print, r, 0.0, [print.number(), flat as u32 as f32, 0.0, 0.0], paint);
    }

    fn point(&self, p: Vec3) -> Vec2 {
        let q = self.state.m * p;
        q.truncate() / q.z
    }

    /// Converts a position in the current space to the canvas.
    pub fn locate(&self, p: Vec2) -> Vec2 {
        self.point(p.extend(1.0))
    }

    fn vertex(&mut self, p: Vec3, local: Vec2, alpha: f32) {
        let at = self.state.m * p;
        let place = self.state.frame.map_or(Vec2::ZERO, |f| {
            let q = f * at;
            q.truncate() / q.z
        });
        self.vertices.push(Vertex {
            pos: at.to_array(),
            place: place.to_array(),
            local: local.to_array(),
            alpha: alpha * self.state.alpha,
            shape: self.shapes.len() as u32,
        });
    }

    pub(crate) fn describe(&self, kind: ShapeKind, half: Vec2, radius: f32, p: &Paint) -> Shape {
        let (fill0, fill1, grad) = match p.fill {
            Fill::Solid(c) => (c, c, [0.0; 4]),
            Fill::Linear(a, b, angle) => {
                let d = Vec2::from_angle(angle);
                let extent = (d.x * half.x).abs() + (d.y * half.y).abs();
                (a, b, [d.x, d.y, 0.5 / extent.max(1e-6), 0.5])
            }
        };
        let (id, pitch, strength) = match p.pattern {
            Pattern::None => (0.0, 1.0, 0.0),
            Pattern::Hatch(a, b) => (1.0, a, b),
            Pattern::Carbon(a, b) => (2.0, a, b),
        };
        Shape {
            half: half.to_array(),
            radius: radius.min(half.x.min(half.y)),
            kind: kind as u32,
            fill0: fill0.array(),
            fill1: fill1.array(),
            grad,
            stroke: p.stroke.1.array(),
            glow: p.glow.1.array(),
            params: [p.stroke.0, p.glow.0, p.soft, p.additive as u32 as f32],
            pattern: [id, pitch, strength, 1.0],
            k: [0.0; 4],
            atlas: [0.0; 4],
            clip: self.state.clip,
        }
    }

    /// Adds a quad with room for the glow and the soft edge.
    fn quad(&mut self, center: Vec2, half: Vec2, shape: Shape) {
        if self.state.alpha <= 0.0 {
            return;
        }
        let e = half + shape.params[1] + shape.params[2] + 1.5;
        let base = self.vertices.len() as u32;
        for s in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)] {
            self.vertex((center + s * e).extend(1.0), s * e, 1.0);
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        self.shapes.push(shape);
    }

    /// Draws any kind of shape. See [`ShapeKind`] for `k`.
    pub fn shape(&mut self, kind: ShapeKind, r: Rect, radius: f32, k: [f32; 4], paint: impl Into<Paint>) {
        let paint = paint.into();
        let half = vec2(r.w / 2.0, r.h / 2.0);
        if let Some((offset, blur, color)) = paint.shadow {
            let p = Paint { fill: Fill::Solid(color), soft: blur, ..Default::default() };
            self.quad(r.center() + offset, half, Shape { k, ..self.describe(kind, half, radius, &p) });
        }
        self.quad(r.center(), half, Shape { k, ..self.describe(kind, half, radius, &paint) });
    }

    pub fn rect(&mut self, r: Rect, radius: f32, paint: impl Into<Paint>) {
        self.shape(ShapeKind::Rect, r, radius, [0.0; 4], paint);
    }
    pub fn ellipse(&mut self, c: Vec2, rx: f32, ry: f32, paint: impl Into<Paint>) {
        // A circle scaled by the transform, so its edge stays exact.
        self.scope(|s| {
            s.scale_at(c, 1.0, ry / rx.max(1e-6));
            s.rect(Rect::centered(c, 2.0 * rx, 2.0 * rx), rx, paint);
        });
    }
    pub fn circle(&mut self, c: Vec2, r: f32, paint: impl Into<Paint>) {
        self.rect(Rect::centered(c, 2.0 * r, 2.0 * r), r, paint);
    }
    /// Part of a ring. `start` and `sweep` are in turns, clockwise from the top.
    pub fn arc(&mut self, c: Vec2, r: f32, thickness: f32, start: f32, sweep: f32, paint: impl Into<Paint>) {
        self.shape(ShapeKind::Arc, Rect::centered(c, 2.0 * r, 2.0 * r), r, [start, sweep, thickness, 0.0], paint);
    }
    pub fn star(&mut self, c: Vec2, r: f32, paint: impl Into<Paint>) {
        self.shape(ShapeKind::Star, Rect::centered(c, 2.0 * r, 2.0 * r), r, [0.0; 4], paint);
    }
    /// Soft round light, brightest in the middle.
    pub fn light(&mut self, c: Vec2, r: f32, color: Color) {
        self.shape(ShapeKind::Glow, Rect::centered(c, 2.0 * r, 2.0 * r), r, [0.0; 4], Paint::from(color).additive());
    }
    pub fn line(&mut self, a: Vec2, b: Vec2, width: f32, paint: impl Into<Paint>) {
        let d = b - a;
        self.scope(|s| {
            s.transform(Mat3::from_translation((a + b) / 2.0) * Mat3::from_angle(d.to_angle()));
            s.rect(Rect::centered(Vec2::ZERO, d.length() + width, width), width / 2.0, paint);
        });
    }

    /// A ribbon with one row of (left, right) points at a time. Each point is a homogeneous position and its local
    /// coordinates in the shape. Each row has an opacity.
    pub fn strip(
        &mut self,
        kind: ShapeKind,
        half: Vec2,
        radius: f32,
        k: [f32; 4],
        paint: &Paint,
        rows: impl IntoIterator<Item = ([(Vec3, Vec2); 2], f32)>,
    ) {
        let base = self.vertices.len() as u32;
        let mut n = 0;
        for ([l, r], alpha) in rows {
            self.vertex(l.0, l.1, alpha);
            self.vertex(r.0, r.1, alpha);
            n += 1;
        }
        if n < 2 {
            self.vertices.truncate(base as usize);
            return;
        }
        for i in 0..n - 1 {
            let b = base + i * 2;
            self.indices.extend([b, b + 1, b + 3, b, b + 3, b + 2]);
        }
        let shape = Shape { k, ..self.describe(kind, half, radius, paint) };
        self.shapes.push(shape);
    }

    /// Like [`Self::strip`], for a part of a highway lane. Local x is across, y along it.
    pub fn beam(&mut self, beam: &Beam, paint: &Paint, rows: impl IntoIterator<Item = ([(Vec3, Vec2); 2], f32)>) {
        let before = self.shapes.len();
        self.strip(ShapeKind::Beam, Vec2::ZERO, 0.0, [0.0; 4], paint, rows);
        let Some(shape) = self.shapes.get_mut(before) else { return };
        let (pulse, open) = (beam.pulse.unwrap_or_default(), beam.open.unwrap_or_default());
        (shape.radius, shape.half) = (open.0, [0.0, open.1]);
        shape.k = [pulse.0, pulse.1, beam.outline as u8 as f32, 0.0];
        shape.grad = beam.joint;
        shape.pattern = [beam.lit.0, beam.lit.1, beam.spike as u8 as f32, 0.0];
        shape.atlas = [beam.shake[0], beam.shake[1], beam.shake[2], 0.0];
    }

    /// Draws one line of text and returns its width. `pos.y` is the baseline.
    pub fn text(
        &mut self,
        fonts: &mut Fonts,
        face: Face,
        text: &str,
        pos: Vec2,
        size: f32,
        align: Align,
        paint: impl Into<Paint>,
    ) -> f32 {
        let paint = paint.into();
        let width = fonts.width(face, text, size);
        let mut x = pos.x
            - match align {
                Align::Left => 0.0,
                Align::Center => width / 2.0,
                Align::Right => width,
            };
        let start = x;
        if self.state.mirrored && !text.chars().all(|c| crate::icon::ALL.contains(&c)) {
            self.scope(|c| {
                c.state.mirrored = false;
                c.scale_at(vec2(start + width / 2.0, 0.0), -1.0, 1.0);
                c.text(fonts, face, text, vec2(start, pos.y), size, Align::Left, paint);
            });
            return width;
        }
        // All shadows first, so that none covers a letter.
        for shadow in [true, false] {
            let (offset, p) = match (shadow, paint.shadow) {
                (true, Some((offset, blur, color))) => {
                    (offset, Paint { fill: Fill::Solid(color), soft: blur, ..Default::default() })
                }
                (true, None) => continue,
                _ => (Vec2::ZERO, paint),
            };
            x = start;
            let mut prev = None;
            for c in text.chars() {
                x += fonts.kern(face, prev, c) * size;
                prev = Some(c);
                let g = fonts.glyph(face, c);
                if g.atlas[2] > 0.0 && self.state.alpha > 0.0 {
                    self.glyph(g.atlas, vec2(x, pos.y) + g.offset * size + offset, size, &p);
                }
                x += g.advance * size;
            }
        }
        width
    }

    fn glyph(&mut self, atlas: [f32; 4], top_left: Vec2, size: f32, paint: &Paint) {
        let scale = size / 72.0;
        let half = vec2(atlas[2], atlas[3]) * scale / 2.0;
        let mut shape = self.describe(ShapeKind::Glyph, half, 0.0, paint);
        // Gradients cover the cap height, not the padded box.
        shape.grad[2] *= half.y / (half.y - SPREAD * scale).max(1e-3);
        shape.pattern[3] = SPREAD * scale;
        // The distance field ends at its spread, so glow and blur have to stay within it.
        let reach = SPREAD * scale * 0.94;
        shape.params[1] = shape.params[1].min(reach);
        shape.params[2] = shape.params[2].min(reach);
        shape.atlas = atlas.map(|v| v / ATLAS_SIZE as f32);
        let center = top_left + half;
        let base = self.vertices.len() as u32;
        for s in [vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)] {
            self.vertex((center + s * half).extend(1.0), s * half, 1.0);
        }
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        self.shapes.push(shape);
    }
}

/// Distance from the viewer to the screen, in canvas units.
const EYE: f32 = 2200.0;

/// See [`Canvas::tilt`].
pub fn tilted(pivot: Vec2, yaw: f32, pitch: f32, near: f32) -> Mat3 {
    // The viewer is in front of the middle of the 1920 x 1200 layout, whatever the pivot.
    let middle = vec2(960.0, 600.0);
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    // z points away from the viewer.
    let (right, down) = (vec3(cy, 0.0, sy), vec3(sy * sp, cp, -cy * sp));
    let at = (pivot - middle).extend(EYE - near);
    let see = |v: Vec3| vec3(v.x + middle.x * v.z / EYE, v.y + middle.y * v.z / EYE, v.z / EYE);
    Mat3::from_cols(see(right), see(down), see(at)) * Mat3::from_translation(-pivot)
}

/// Projective transform that takes `rect` to four corners (top left, top right, bottom right, bottom left), for flat
/// panels in perspective.
pub fn homography(rect: Rect, to: [Vec2; 4]) -> Mat3 {
    let [a, b, c, d] = to;
    let (d1, d2, s) = (b - c, d - c, a - b + c - d);
    let det = d1.x * d2.y - d2.x * d1.y;
    let (g, h) =
        if det.abs() < 1e-9 { (0.0, 0.0) } else { ((s.x * d2.y - d2.x * s.y) / det, (d1.x * s.y - s.x * d1.y) / det) };
    let unit = Mat3::from_cols(
        vec3(b.x - a.x + g * b.x, b.y - a.y + g * b.y, g),
        vec3(d.x - a.x + h * d.x, d.y - a.y + h * d.y, h),
        vec3(a.x, a.y, 1.0),
    );
    unit * Mat3::from_scale(vec2(1.0 / rect.w, 1.0 / rect.h)) * Mat3::from_translation(vec2(-rect.x, -rect.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homography_hits_all_corners() {
        let to = [vec2(434.0, 590.0), vec2(519.0, 581.0), vec2(535.0, 977.0), vec2(481.0, 997.0)];
        let r = Rect::new(10.0, 20.0, 100.0, 400.0);
        let mut c = Canvas::new(vec2(1920.0, 1200.0));
        c.transform(homography(r, to));
        for (p, want) in [
            (vec2(10.0, 20.0), to[0]),
            (vec2(110.0, 20.0), to[1]),
            (vec2(110.0, 420.0), to[2]),
            (vec2(10.0, 420.0), to[3]),
        ] {
            assert!(c.locate(p).distance(want) < 0.01, "{p} -> {} not {want}", c.locate(p));
        }
    }

    #[test]
    fn tilting_turns_about_the_pivot() {
        let (pivot, right, below) = (vec2(400.0, 500.0), vec2(900.0, 500.0), vec2(400.0, 900.0));
        let mut c = Canvas::new(vec2(1920.0, 1200.0));
        c.tilt(pivot, 0.0, 0.0, 0.0);
        assert!([pivot, right, below].iter().all(|&p| c.locate(p).distance(p) < 0.01), "nothing turned, nothing moved");
        c.reset(vec2(1920.0, 1200.0));
        c.tilt(pivot, 0.4, 0.0, 0.0);
        assert!(c.locate(pivot).distance(pivot) < 0.01);
        assert!(c.locate(right).x < right.x - 20.0, "the right side is further away");
        assert!(c.within(c.locate(right)).distance(right) < 0.01, "and back again");
        c.reset(vec2(1920.0, 1200.0));
        c.tilt(vec2(960.0, 600.0), 0.0, 0.0, 1100.0);
        assert!((c.locate(vec2(1060.0, 600.0)).x - 1160.0).abs() < 0.01, "half as far is twice as large");
    }

    #[test]
    fn a_clip_follows_its_panel() {
        let mut c = Canvas::new(vec2(1920.0, 1200.0));
        c.tilt(vec2(400.0, 500.0), 0.5, 0.1, 0.0);
        c.clip(Rect::new(100.0, 100.0, 400.0, 300.0));
        c.translate(50.0, 20.0);
        c.clip(Rect::new(0.0, 0.0, 100.0, 1000.0));
        c.rect(Rect::new(0.0, 0.0, 10.0, 10.0), 0.0, Color::WHITE);
        // The outer clip in inner coordinates: 50 to the right and 20 down.
        let clip = c.shapes[0].clip;
        assert!(clip.iter().zip([50.0, 80.0, 100.0, 380.0]).all(|(a, b)| (a - b).abs() < 0.05), "{clip:?}");
        let v = c.vertices[0];
        assert!((v.place[0] - v.local[0] - 5.0).abs() < 0.01 && (v.place[1] - v.local[1] - 5.0).abs() < 0.01);
    }

    #[test]
    fn scopes_restore_state_and_shapes_stay_consistent() {
        let mut c = Canvas::new(vec2(100.0, 100.0));
        c.scope(|c| {
            c.translate(50.0, 0.0).fade(0.5);
            c.rect(Rect::new(0.0, 0.0, 10.0, 10.0), 2.0, Paint::from(Color::WHITE).shadow(1.0, 1.0, 4.0, Color::BLACK));
        });
        assert_eq!(c.locate(Vec2::ZERO), Vec2::ZERO);
        assert_eq!((c.shapes.len(), c.vertices.len(), c.indices.len()), (2, 8, 12));
        assert!(c.vertices.iter().all(|v| (v.shape as usize) < c.shapes.len() && v.alpha == 0.5));
    }

    #[test]
    fn storage_layout_matches_the_shader() {
        assert_eq!((std::mem::size_of::<Shape>(), std::mem::size_of::<Vertex>()), (176, 36));
    }
}
