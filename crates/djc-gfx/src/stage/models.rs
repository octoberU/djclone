//! The models in the street, built from boxes, lathed shapes and tubes.

use djc_ui::{RECORD, RECORD_RADIUS, Vec2, Vec3, vec2, vec3};
use std::f32::consts::TAU;

/// How a surface looks. The numbers match `stage.wgsl`.
#[derive(Clone, Copy, PartialEq)]
#[repr(u32)]
pub enum Skin {
    Plain = 0,
    Wall = 1,
    Ground = 2,
    Record = 3,
    Metal = 4,
    /// Black cloth and paint of loudspeakers.
    Rough = 5,
    /// Emits light.
    Lamp = 6,
    /// The rim of the platter, with its strobe dots.
    Strobe = 7,
    /// Paper and rubber of a loudspeaker, which moves with the beat.
    Cone = 8,
    /// The printed side of a spray can.
    Can = 9,
    /// Cast metal under satin paint.
    Cast = 10,
    Chrome = 11,
    /// Metal with fine ridges, for grip.
    Knurl = 12,
    /// The printed scale of the pitch slider.
    Scale = 13,
    Rubber = 14,
}

/// The skins that have a shader of their own; the rest share one.
pub const SPECIAL: [Skin; 3] = [Skin::Wall, Skin::Ground, Skin::Record];

/// Which transform applies.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Part {
    Still = 0,
    Platter = 1,
    Arm = 2,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 3],
    /// Skin in the low half, part in the high half.
    kind: u32,
}

impl Vertex {
    pub fn at(&self) -> Vec3 {
        self.pos.into()
    }
    pub fn normal(&self) -> Vec3 {
        self.normal.into()
    }
    pub fn color(&self) -> Vec3 {
        self.color.into()
    }
    pub fn skin(&self) -> u32 {
        self.kind & 0xffff
    }
    pub fn part(&self) -> u32 {
        self.kind >> 16
    }
    /// Equal for vertices at the same place with the same normal.
    pub fn key(&self) -> [i32; 6] {
        let (p, n) = (self.at() * 5000.0, self.normal() * 50.0);
        [p.x, p.y, p.z, n.x, n.y, n.z].map(|v| v.round() as i32)
    }
    /// Equal for vertices that pass through the same place as the platter turns.
    pub fn ring(&self) -> [i32; 6] {
        let out = vec2(self.pos[0] - RECORD.x, self.pos[2] - RECORD.z);
        let slope = out.normalize_or_zero().dot(vec2(self.normal[0], self.normal[2]));
        [out.length() * 5000.0, self.pos[1] * 5000.0, slope * 50.0, self.normal[1] * 50.0, 0.0, 0.0]
            .map(|v| v.round() as i32)
    }
    /// Index of the shader that draws it: that of a special skin, or the last.
    pub fn group(&self) -> usize {
        SPECIAL.iter().position(|&s| s as u32 == self.kind & 0xffff).unwrap_or(SPECIAL.len())
    }
}

#[derive(Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// Where a shape is put: leaned, then turned about its upright axis, then moved.
#[derive(Clone, Copy)]
struct Put {
    at: Vec3,
    yaw: f32,
    lean: f32,
}

fn put(x: f32, y: f32, z: f32) -> Put {
    Put { at: vec3(x, y, z), yaw: 0.0, lean: 0.0 }
}

impl Put {
    fn yaw(self, yaw: f32) -> Self {
        Self { yaw, ..self }
    }
    fn turn(&self, v: Vec3) -> Vec3 {
        let (s, c) = self.lean.sin_cos();
        let v = vec3(v.x * c - v.y * s, v.x * s + v.y * c, v.z);
        let (s, c) = self.yaw.sin_cos();
        vec3(v.x * c + v.z * s, v.y, v.z * c - v.x * s)
    }
    fn point(&self, v: Vec3) -> Vec3 {
        self.at + self.turn(v)
    }
    /// A place relative to this one.
    fn on(&self, x: f32, y: f32, z: f32) -> Self {
        Self { at: self.point(vec3(x, y, z)), ..*self }
    }
}

const BLACK: Vec3 = vec3(0.035, 0.033, 0.040);
const STEEL: Vec3 = vec3(0.62, 0.61, 0.64);

impl Mesh {
    fn push(&mut self, pos: Vec3, normal: Vec3, uv: Vec2, color: Vec3, skin: Skin, part: Part) -> u32 {
        self.vertices.push(Vertex {
            pos: pos.to_array(),
            normal: normal.to_array(),
            uv: uv.to_array(),
            color: color.to_array(),
            kind: skin as u32 | (part as u32) << 16,
        });
        self.vertices.len() as u32 - 1
    }

    fn quad(&mut self, corners: [Vec3; 4], normal: Vec3, skin: Skin) {
        let uv = [vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)];
        let i: Vec<u32> =
            corners.iter().zip(uv).map(|(&p, uv)| self.push(p, normal, uv, Vec3::ONE, skin, Part::Still)).collect();
        self.indices.extend([i[0], i[1], i[2], i[0], i[2], i[3]]);
    }

    /// A box standing on its place, with rounded edges.
    fn block(&mut self, put: Put, size: Vec3, round: f32, color: Vec3, skin: Skin, part: Part) {
        let h = size / 2.0;
        let r = round.min(h.x.min(h.y).min(h.z));
        // Large faces are divided, because light is stored per vertex.
        let grid = |h: f32| -> Vec<f32> {
            let inner = 2.0 * (h - r);
            let finest = if skin == Skin::Cast { 0.016 } else { 0.05 };
            let steps = if inner > 0.24 { (inner / finest).ceil() as i32 } else { 1 };
            [-h, -h + r * 0.29]
                .into_iter()
                .chain((0..=steps).map(|i| -h + r + inner * i as f32 / steps as f32))
                .chain([h - r * 0.29, h])
                .collect()
        };
        for axis in 0..3 {
            for side in [-1.0f32, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let (gu, gv) = (grid(h[u]), grid(h[v]));
                let first = self.vertices.len() as u32;
                for &b in &gv {
                    for &a in &gu {
                        let mut q = Vec3::ZERO;
                        (q[axis], q[u], q[v]) = (side * h[axis], a, b);
                        let core = q.clamp(-h + r, h - r);
                        let n = (q - core).normalize_or(Vec3::Y);
                        let p = core + n * r + vec3(0.0, h.y, 0.0);
                        let uv = vec2(a / size[u].max(1e-6) + 0.5, b / size[v].max(1e-6) + 0.5);
                        self.push(put.point(p), put.turn(n), uv, color, skin, part);
                    }
                }
                let row = gu.len() as u32;
                for j in 0..gv.len() as u32 - 1 {
                    for i in 0..row - 1 {
                        let k = first + j * row + i;
                        self.indices.extend([k, k + 1, k + 1 + row, k, k + 1 + row, k + row]);
                    }
                }
            }
        }
    }

    /// Lathes a profile of (radius, height) about an axis: up, or toward the front with `front`.
    fn lathe(&mut self, put: Put, profile: &[(f32, f32)], front: bool, color: Vec3, skin: Skin, part: Part) {
        let round: u32 = if profile.iter().any(|p| p.0 > 0.3) { 144 } else { 48 };
        let axis = |v: Vec3| if front { vec3(v.x, -v.z, v.y) } else { v };
        for s in profile.windows(2) {
            let (a, b) = (vec2(s[0].0, s[0].1), vec2(s[1].0, s[1].1));
            // Flat normals along the profile, so edges stay crisp.
            let along = (b - a).normalize_or(Vec2::X);
            let n = vec2(along.y, -along.x);
            let first = self.vertices.len() as u32;
            for i in 0..=round {
                let turn = i as f32 / round as f32;
                let (sin, cos) = (turn * TAU).sin_cos();
                for p in [a, b] {
                    let pos = axis(vec3(p.x * cos, p.y, p.x * sin));
                    self.push(
                        put.point(pos),
                        put.turn(axis(vec3(n.x * cos, n.y, n.x * sin))),
                        vec2(turn, p.x),
                        color,
                        skin,
                        part,
                    );
                }
            }
            for i in 0..round {
                let k = first + i * 2;
                self.indices.extend([k, k + 1, k + 3, k, k + 3, k + 2]);
            }
        }
    }

    fn tube(&mut self, points: &[Vec3], radius: f32, color: Vec3, skin: Skin, part: Part) {
        const N: u32 = 10;
        let first = self.vertices.len() as u32;
        for (i, &p) in points.iter().enumerate() {
            let along = (points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)]).normalize_or(Vec3::X);
            let side = along.cross(if along.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize();
            let up = side.cross(along);
            for k in 0..=N {
                let (s, c) = (k as f32 / N as f32 * TAU).sin_cos();
                let n = side * c + up * s;
                self.push(p + n * radius, n, vec2(k as f32 / N as f32, i as f32), color, skin, part);
            }
        }
        for i in 0..points.len() as u32 - 1 {
            for k in 0..N {
                let a = first + i * (N + 1) + k;
                self.indices.extend([a, a + 1, a + N + 2, a, a + N + 2, a + N + 1]);
            }
        }
    }

    fn cable(&mut self, points: &[Vec3], radius: f32) {
        // Catmull-Rom spline through the points.
        let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
        let mut path = vec![];
        for i in 0..points.len() as isize - 1 {
            let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
            for k in 0..14 {
                let t = k as f32 / 14.0;
                path.push(
                    0.5 * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t),
                );
            }
        }
        path.push(at(points.len() as isize - 1));
        self.tube(&path, radius, BLACK, Skin::Plain, Part::Still);
    }

    fn driver(&mut self, put: Put, r: f32) {
        self.lathe(
            put,
            &[(r * 1.12, -0.090), (r * 1.12, 0.014), (r * 1.09, 0.022), (r, 0.022), (r * 0.98, 0.008)],
            true,
            STEEL * 0.55,
            Skin::Metal,
            Part::Still,
        );
        let ring: Vec<(f32, f32)> = (0..=6)
            .map(|i| {
                let a = i as f32 / 6.0;
                (r * (0.98 - 0.14 * a), 0.008 + 0.022 * (a * std::f32::consts::PI).sin())
            })
            .collect();
        self.lathe(put, &ring, true, BLACK * 1.3, Skin::Cone, Part::Still);
        self.lathe(
            put,
            &[(r * 0.84, 0.008), (r * 0.55, -0.045), (r * 0.30, -0.075)],
            true,
            vec3(0.085, 0.080, 0.090),
            Skin::Cone,
            Part::Still,
        );
        let cap: Vec<(f32, f32)> = (0..=6)
            .map(|i| {
                let a = i as f32 / 6.0 * TAU / 4.0;
                (r * 0.31 * a.cos(), -0.075 + r * 0.16 * a.sin())
            })
            .collect();
        self.lathe(put, &cap, true, vec3(0.16, 0.15, 0.17), Skin::Cone, Part::Still);
        for i in 0..8 {
            let (s, c) = (i as f32 / 8.0 * TAU).sin_cos();
            self.lathe(
                put.on(c * r * 1.055, s * r * 1.055, 0.022),
                &[(0.010, 0.0), (0.008, 0.006), (0.0, 0.006)],
                true,
                STEEL,
                Skin::Metal,
                Part::Still,
            );
        }
    }

    fn cabinet(&mut self, put: Put, size: Vec3, drivers: &[(f32, f32, f32)]) {
        self.block(put, size, 0.025, BLACK, Skin::Rough, Part::Still);
        let front = size.z / 2.0;
        for &(x, y, r) in drivers {
            self.driver(put.on(x, y, front + 0.082), r);
        }
        // Metal corners.
        for x in [-1.0, 1.0] {
            for y in [0.0, size.y - 0.09] {
                self.block(
                    put.on(x * (size.x / 2.0 - 0.040), y, front - 0.040),
                    vec3(0.090, 0.090, 0.090),
                    0.02,
                    STEEL * 0.7,
                    Skin::Metal,
                    Part::Still,
                );
            }
        }
    }

    fn can(&mut self, put: Put, color: Vec3) {
        self.lathe(
            put,
            &[(0.0, 0.0), (0.036, 0.0), (0.038, 0.005), (0.038, 0.012), (0.035, 0.014)],
            false,
            STEEL,
            Skin::Metal,
            Part::Still,
        );
        self.lathe(put, &[(0.035, 0.014), (0.035, 0.172)], false, color, Skin::Can, Part::Still);
        self.lathe(
            put,
            &[
                (0.035, 0.172),
                (0.037, 0.175),
                (0.033, 0.184),
                (0.022, 0.196),
                (0.014, 0.199),
                (0.014, 0.206),
                (0.0, 0.206),
            ],
            false,
            STEEL,
            Skin::Metal,
            Part::Still,
        );
        self.lathe(
            put.on(0.0, 0.206, 0.0),
            &[(0.009, 0.0), (0.009, 0.018), (0.007, 0.021), (0.0, 0.021)],
            false,
            color,
            Skin::Plain,
            Part::Still,
        );
    }

    fn turntable(&mut self) {
        // The flight case it stands on, with its metal edges.
        let (w, h, d) = (1.30, 0.86, 0.98);
        let case = put(RECORD.x + 0.13, 0.0, RECORD.z);
        self.block(case, vec3(w, h, d), 0.012, vec3(0.055, 0.050, 0.062), Skin::Rough, Part::Still);
        for x in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                self.block(
                    case.on(x * w / 2.0, 0.0, z * d / 2.0),
                    vec3(0.045, h, 0.045),
                    0.008,
                    STEEL * 0.8,
                    Skin::Metal,
                    Part::Still,
                );
                for y in [-0.012, h - 0.05] {
                    self.block(
                        case.on(x * w / 2.0, y, z * d / 2.0),
                        vec3(0.092, 0.066, 0.092),
                        0.030,
                        STEEL,
                        Skin::Metal,
                        Part::Still,
                    );
                }
            }
            self.block(
                case.on(x * w / 2.0, h - 0.022, 0.0),
                vec3(0.042, 0.032, d),
                0.006,
                STEEL * 0.8,
                Skin::Metal,
                Part::Still,
            );
        }
        for z in [-1.0, 1.0] {
            for y in [0.0, h * 0.62, h - 0.022] {
                self.block(
                    case.on(0.0, y, z * d / 2.0),
                    vec3(w, 0.032, 0.042),
                    0.006,
                    STEEL * 0.8,
                    Skin::Metal,
                    Part::Still,
                );
            }
        }
        for x in [-0.36, 0.36] {
            self.block(
                case.on(x, h * 0.55, d / 2.0),
                vec3(0.13, 0.15, 0.030),
                0.012,
                STEEL * 0.75,
                Skin::Metal,
                Part::Still,
            );
            self.block(
                case.on(x, h * 0.59, d / 2.0 + 0.018),
                vec3(0.060, 0.075, 0.020),
                0.006,
                STEEL,
                Skin::Metal,
                Part::Still,
            );
        }
        self.deck(case.on(0.0, h + 0.010, 0.0));
    }

    /// Lathes a profile of (radius, distance along) about the line between two points.
    fn turned(&mut self, from: Vec3, to: Vec3, profile: &[(f32, f32)], color: Vec3, skin: Skin, part: Part) {
        const N: u32 = 40;
        let axis = (to - from).normalize();
        let side = axis.cross(if axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize();
        let up = side.cross(axis);
        for s in profile.windows(2) {
            let (a, b) = (vec2(s[0].0, s[0].1), vec2(s[1].0, s[1].1));
            let along = (b - a).normalize_or(Vec2::X);
            let first = self.vertices.len() as u32;
            for i in 0..=N {
                let turn = i as f32 / N as f32;
                let (sin, cos) = (turn * TAU).sin_cos();
                let out = side * cos + up * sin;
                for p in [a, b] {
                    self.push(
                        from + out * p.x + axis * p.y,
                        out * along.y - axis * along.x,
                        vec2(turn, p.y),
                        color,
                        skin,
                        part,
                    );
                }
            }
            for i in 0..N {
                let k = first + i * 2;
                self.indices.extend([k, k + 1, k + 3, k, k + 3, k + 2]);
            }
        }
    }

    /// The turntable: a cast top on a rubber base, a heavy platter and an S-shaped arm.
    fn deck(&mut self, deck: Put) {
        let still = Part::Still;
        for x in [-0.51, 0.51] {
            for z in [-0.385, 0.385] {
                self.lathe(
                    deck.on(x, 0.0, z),
                    &[
                        (0.044, 0.0),
                        (0.052, 0.006),
                        (0.052, 0.018),
                        (0.047, 0.021),
                        (0.052, 0.024),
                        (0.052, 0.046),
                        (0.0, 0.046),
                    ],
                    false,
                    STEEL * 0.45,
                    Skin::Metal,
                    still,
                );
            }
        }
        self.block(
            deck.on(0.0, 0.040, 0.0),
            vec3(1.176, 0.050, 0.916),
            0.012,
            vec3(0.022, 0.021, 0.024),
            Skin::Rubber,
            still,
        );
        self.block(deck.on(0.0, 0.086, 0.0), vec3(1.20, DECK_TOP - 0.086, 0.94), 0.010, CAST, Skin::Cast, still);
        let top = |x: f32, z: f32| deck.on(x, DECK_TOP, z);

        // The platter in its well. Its sloped rim carries the strobe dots.
        let platter = put(RECORD.x, deck.at.y + DECK_TOP, RECORD.z);
        self.lathe(
            platter,
            &[(0.458, 0.0002), (0.456, 0.0022), (0.449, 0.0016), (0.449, 0.0006), (0.0, 0.0006)],
            false,
            vec3(0.018, 0.018, 0.020),
            Skin::Rubber,
            still,
        );
        self.lathe(
            platter,
            &[(0.436, 0.003), (0.444, 0.005), (0.444, 0.009)],
            false,
            vec3(0.66, 0.65, 0.67),
            Skin::Chrome,
            Part::Platter,
        );
        self.lathe(
            platter,
            &[(0.444, 0.009), (0.430, 0.041)],
            false,
            vec3(0.13, 0.13, 0.14),
            Skin::Strobe,
            Part::Platter,
        );
        self.lathe(
            platter,
            &[(0.430, 0.041), (0.426, 0.044), (0.412, 0.044), (0.410, 0.041), (0.0, 0.041)],
            false,
            vec3(0.70, 0.69, 0.71),
            Skin::Chrome,
            Part::Platter,
        );
        let record = put(RECORD.x, RECORD.y, RECORD.z);
        self.lathe(
            record,
            &[(0.396, -0.019), (0.398, -0.017), (0.398, -0.009), (0.0, -0.009)],
            false,
            vec3(0.030, 0.028, 0.034),
            Skin::Rubber,
            Part::Platter,
        );
        let r = RECORD_RADIUS;
        self.lathe(
            record,
            &[(r - 0.004, -0.0075), (r - 0.001, -0.0065), (r, -0.0045), (r - 0.0005, -0.0022), (r - 0.003, -0.0002)],
            false,
            vec3(0.012, 0.011, 0.013),
            Skin::Rubber,
            Part::Platter,
        );
        self.lathe(record, &[(r - 0.003, 0.0), (0.0, 0.0)], false, BLACK, Skin::Record, Part::Platter);
        self.lathe(
            record,
            &[(0.0098, 0.0), (0.0098, 0.018), (0.0088, 0.024), (0.0060, 0.0285), (0.0, 0.030)],
            false,
            vec3(0.80, 0.79, 0.80),
            Skin::Chrome,
            Part::Platter,
        );

        // Start button, speed buttons, and the power switch with the strobe lamp in it.
        let button = |m: &mut Self, x: f32, z: f32, w: f32, d: f32, tall: f32| {
            m.block(
                top(x, z).on(0.0, -0.004, 0.0),
                vec3(w + 0.012, 0.0052, d + 0.012),
                0.001,
                vec3(0.012, 0.012, 0.013),
                Skin::Rubber,
                still,
            );
            m.block(top(x, z), vec3(w, tall, d), 0.0035, CAST * 1.08, Skin::Cast, still);
        };
        button(self, -0.525, 0.398, 0.098, 0.090, 0.0125);
        button(self, -0.425, 0.424, 0.050, 0.030, 0.0085);
        button(self, -0.360, 0.424, 0.050, 0.030, 0.0085);
        for x in [-0.425, -0.360] {
            self.lathe(
                top(x, 0.394),
                &[(0.0042, 0.0), (0.0042, 0.0018), (0.0, 0.0024)],
                false,
                if x < -0.4 { vec3(3.2, 0.24, 0.08) } else { vec3(0.10, 0.012, 0.008) },
                if x < -0.4 { Skin::Lamp } else { Skin::Plain },
                still,
            );
        }
        let tower = top(-0.545, 0.250);
        self.lathe(
            tower,
            &[(0.041, 0.0), (0.041, 0.003), (0.0365, 0.005), (0.0365, 0.030), (0.034, 0.032)],
            false,
            CAST * 0.9,
            Skin::Cast,
            still,
        );
        self.lathe(tower, &[(0.034, 0.032), (0.034, 0.050)], false, STEEL, Skin::Knurl, still);
        self.lathe(
            tower,
            &[(0.034, 0.050), (0.031, 0.053), (0.0, 0.053)],
            false,
            vec3(0.62, 0.61, 0.63),
            Skin::Chrome,
            still,
        );
        self.block(
            tower.on(0.0, 0.0532, 0.018),
            vec3(0.0035, 0.0009, 0.016),
            0.0004,
            vec3(0.75, 0.05, 0.03),
            Skin::Plain,
            still,
        );
        // The strobe lamp, aimed at the rim of the platter.
        self.block(
            tower.on(0.030, 0.012, -0.018).yaw(0.54),
            vec3(0.018, 0.013, 0.026),
            0.002,
            vec3(4.2, 0.30, 0.08),
            Skin::Lamp,
            still,
        );
        // The target light beside the platter.
        let light = top(0.262, 0.402);
        self.lathe(
            light,
            &[(0.026, 0.0), (0.026, 0.0022), (0.0175, 0.0026), (0.0175, 0.044), (0.0155, 0.046), (0.0, 0.046)],
            false,
            vec3(0.70, 0.69, 0.70),
            Skin::Chrome,
            still,
        );
        self.block(
            light.on(-0.0145, 0.026, -0.009).yaw(0.55),
            vec3(0.008, 0.012, 0.010),
            0.002,
            vec3(3.0, 2.3, 1.5),
            Skin::Lamp,
            still,
        );
        // 45 adapter in its corner.
        self.lathe(
            top(-0.520, -0.392),
            &[(0.058, 0.0), (0.058, 0.0014), (0.052, 0.0016)],
            false,
            vec3(0.02, 0.02, 0.022),
            Skin::Rubber,
            still,
        );
        self.lathe(
            top(-0.520, -0.392),
            &[
                (0.051, 0.0),
                (0.051, 0.007),
                (0.047, 0.0105),
                (0.030, 0.0125),
                (0.0125, 0.0130),
                (0.0115, 0.010),
                (0.0115, 0.002),
                (0.0, 0.002),
            ],
            false,
            vec3(0.74, 0.73, 0.75),
            Skin::Chrome,
            still,
        );
        // Hinges for a lid.
        for x in [-0.36, 0.36] {
            self.block(
                deck.on(x, 0.090, -0.474),
                vec3(0.110, 0.062, 0.030),
                0.004,
                vec3(0.020, 0.019, 0.022),
                Skin::Rubber,
                still,
            );
        }

        // Pitch slider: a printed scale, a slot, and the slider a little off zero.
        self.block(
            top(0.508, 0.235).on(0.0, -0.0004, 0.0),
            vec3(0.112, 0.0012, 0.400),
            0.0003,
            CAST * 0.86,
            Skin::Scale,
            still,
        );
        self.block(
            top(0.508, 0.235).on(0.0, 0.0007, 0.0),
            vec3(0.016, 0.0006, 0.350),
            0.0002,
            vec3(0.004, 0.004, 0.005),
            Skin::Rubber,
            still,
        );
        let slider = top(0.508, 0.262);
        self.block(slider.on(0.0, 0.004, 0.0), vec3(0.064, 0.010, 0.050), 0.003, CAST * 0.9, Skin::Cast, still);
        self.block(slider.on(0.0, 0.013, 0.0), vec3(0.060, 0.012, 0.018), 0.004, STEEL, Skin::Chrome, still);
        self.block(
            slider.on(0.0, 0.0252, 0.0),
            vec3(0.054, 0.0008, 0.0030),
            0.0003,
            vec3(0.85, 0.85, 0.85),
            Skin::Plain,
            still,
        );

        self.arm(deck.at.y + DECK_TOP);
    }

    /// The tonearm and its base. Built with the arm straight ahead; the shader turns it.
    fn arm(&mut self, deck: f32) {
        let (post, still, arm) = (ARM_POST, Part::Still, Part::Arm);
        let base = put(post.x, deck, post.z);
        // The base, with the height adjustment ring.
        self.lathe(
            base,
            &[(0.134, 0.0), (0.134, 0.0035), (0.128, 0.0060), (0.118, 0.0060)],
            false,
            CAST * 0.95,
            Skin::Cast,
            still,
        );
        self.lathe(base, &[(0.118, 0.004), (0.118, 0.024)], false, STEEL * 0.85, Skin::Knurl, still);
        self.lathe(
            base,
            &[(0.118, 0.024), (0.114, 0.0265), (0.088, 0.0265), (0.086, 0.024)],
            false,
            vec3(0.66, 0.65, 0.67),
            Skin::Chrome,
            still,
        );
        self.lathe(base, &[(0.086, 0.022), (0.050, 0.022)], false, vec3(0.030, 0.029, 0.032), Skin::Rubber, still);
        self.lathe(
            base,
            &[
                (0.050, 0.022),
                (0.050, 0.040),
                (0.046, 0.043),
                (0.034, 0.043),
                (0.030, 0.050),
                (0.030, 0.094),
                (0.027, 0.097),
                (0.0, 0.097),
            ],
            false,
            vec3(0.60, 0.59, 0.61),
            Skin::Chrome,
            still,
        );
        for i in 0..24 {
            // Marks on the ring.
            let (s, c) = (i as f32 / 24.0 * TAU).sin_cos();
            let long = if i % 4 == 0 { 0.018 } else { 0.011 };
            self.block(
                Put { at: base.at + vec3(s * 0.101, 0.0266, c * 0.101), yaw: i as f32 / 24.0 * TAU, lean: 0.0 },
                vec3(0.0016, 0.0004, long),
                0.0001,
                vec3(0.03, 0.03, 0.03),
                Skin::Plain,
                still,
            );
        }
        // Anti-skating knob.
        let skate = base.on(0.108, 0.0, 0.112);
        self.lathe(skate, &[(0.036, 0.0), (0.036, 0.022), (0.031, 0.024)], false, CAST * 0.9, Skin::Cast, still);
        self.lathe(skate, &[(0.030, 0.024), (0.030, 0.040)], false, STEEL * 0.8, Skin::Knurl, still);
        self.lathe(
            skate,
            &[(0.030, 0.040), (0.027, 0.043), (0.0, 0.043)],
            false,
            vec3(0.05, 0.05, 0.055),
            Skin::Rubber,
            still,
        );
        // Cue lever.
        let lever = base.on(0.088, 0.0, 0.052).at;
        self.lathe(
            base.on(0.088, 0.020, 0.052),
            &[(0.014, 0.0), (0.014, 0.024), (0.011, 0.027), (0.0, 0.027)],
            false,
            STEEL,
            Skin::Chrome,
            still,
        );
        self.tube(
            &[lever + vec3(0.0, 0.038, 0.0), lever + vec3(0.014, 0.043, 0.040), lever + vec3(0.017, 0.050, 0.076)],
            0.0036,
            vec3(0.80, 0.79, 0.80),
            Skin::Chrome,
            still,
        );
        self.turned(
            lever + vec3(0.0165, 0.049, 0.070),
            lever + vec3(0.0185, 0.0535, 0.092),
            &[(0.0, 0.0), (0.0062, 0.001), (0.0070, 0.020), (0.0, 0.022)],
            vec3(0.02, 0.02, 0.022),
            Skin::Rubber,
            still,
        );
        self.tube(
            &(0..=10)
                .map(|i| {
                    let a = 0.35 + i as f32 / 10.0 * 0.75 - 0.55;
                    base.at + vec3(a.sin() * 0.074, 0.058, a.cos() * 0.074)
                })
                .collect::<Vec<_>>(),
            0.0040,
            STEEL,
            Skin::Chrome,
            still,
        );
        self.lathe(
            base.on(0.012, 0.022, 0.073),
            &[(0.0055, 0.0), (0.0055, 0.036), (0.0, 0.036)],
            false,
            STEEL,
            Skin::Chrome,
            still,
        );
        // Arm rest, with a clip that holds the tube.
        let rest = base.on((ARM_REST).sin() * 0.255 + 0.030, 0.0, ARM_REST.cos() * 0.255);
        self.lathe(
            rest,
            &[(0.018, 0.0), (0.018, 0.003), (0.0085, 0.006), (0.0085, 0.058), (0.0, 0.058)],
            false,
            STEEL,
            Skin::Chrome,
            still,
        );
        self.block(
            rest.on(0.0, 0.054, 0.0),
            vec3(0.046, 0.007, 0.020),
            0.002,
            vec3(0.022, 0.021, 0.024),
            Skin::Rubber,
            still,
        );
        for x in [-0.019, 0.019] {
            self.block(
                rest.on(x, 0.058, 0.0),
                vec3(0.007, 0.026, 0.020),
                0.002,
                vec3(0.022, 0.021, 0.024),
                Skin::Rubber,
                still,
            );
        }

        // From here on the parts turn with the arm: the yoke with its bearings.
        let at = |x: f32, y: f32, z: f32| post + vec3(x, y, z);
        let steel = vec3(0.78, 0.77, 0.79);
        self.lathe(
            put(post.x, post.y - 0.032, post.z),
            &[(0.040, 0.0), (0.040, 0.008), (0.0, 0.008)],
            false,
            STEEL,
            Skin::Chrome,
            arm,
        );
        for x in [-0.035, 0.035] {
            self.block(
                put(post.x + x, post.y - 0.026, post.z),
                vec3(0.011, 0.054, 0.032),
                0.004,
                STEEL * 0.95,
                Skin::Chrome,
                arm,
            );
            let out = x.signum();
            self.turned(
                at(x + out * 0.004, 0.004, 0.0),
                at(x + out * 0.02, 0.004, 0.0),
                &[(0.0125, 0.0), (0.0125, 0.0045), (0.0100, 0.0065), (0.0, 0.0065)],
                STEEL * 0.7,
                Skin::Knurl,
                arm,
            );
        }
        self.lathe(
            put(post.x, post.y + 0.026, post.z),
            &[(0.0125, -0.012), (0.0125, 0.004), (0.0105, 0.006), (0.0, 0.006)],
            false,
            STEEL,
            Skin::Chrome,
            arm,
        );
        self.block(
            put(post.x, post.y + 0.018, post.z),
            vec3(0.074, 0.009, 0.026),
            0.003,
            STEEL * 0.95,
            Skin::Chrome,
            arm,
        );
        self.block(
            put(post.x, post.y - 0.012, post.z),
            vec3(0.044, 0.028, 0.044),
            0.006,
            STEEL * 0.8,
            Skin::Chrome,
            arm,
        );
        // The S-shaped tube.
        let bends = [
            vec2(0.0, 0.015),
            vec2(0.002, 0.075),
            vec2(0.018, 0.160),
            vec2(0.044, 0.250),
            vec2(0.061, 0.335),
            vec2(0.055, 0.405),
            vec2(0.0305, 0.470),
        ];
        let mut path = vec![];
        for i in 0..bends.len() - 1 {
            let get = |k: isize| bends[k.clamp(0, bends.len() as isize - 1) as usize];
            let i = i as isize;
            let (a, b, c, d) = (get(i - 1), get(i), get(i + 1), get(i + 2));
            for k in 0..12 {
                let t = k as f32 / 12.0;
                let p = 0.5
                    * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t);
                path.push(at(p.x, 0.004 - 0.024 * p.y / 0.47, p.y));
            }
        }
        let end = at(0.0305, -0.020, 0.470);
        path.push(end);
        self.tube(&path, 0.0106, steel, Skin::Chrome, arm);
        self.turned(
            at(0.0, 0.004, 0.018),
            at(0.0, 0.003, 0.050),
            &[(0.0125, 0.0), (0.0175, 0.001), (0.0175, 0.018), (0.0125, 0.021)],
            STEEL * 0.8,
            Skin::Chrome,
            arm,
        );
        // The counterweight, with its numbered ring.
        self.turned(
            at(0.0, 0.004, -0.018),
            at(0.0, 0.004, -0.2),
            &[(0.0125, 0.0), (0.0125, 0.150), (0.0105, 0.152), (0.0, 0.152)],
            steel,
            Skin::Chrome,
            arm,
        );
        self.turned(
            at(0.0, 0.004, -0.052),
            at(0.0, 0.004, -0.2),
            &[(0.014, 0.0), (0.037, 0.001), (0.039, 0.003), (0.039, 0.013), (0.037, 0.014)],
            vec3(0.025, 0.024, 0.027),
            Skin::Rubber,
            arm,
        );
        for i in 0..10 {
            let (s, c) = (i as f32 / 10.0 * TAU).sin_cos();
            self.turned(
                at(s * 0.0388, 0.004 + c * 0.0388, -0.057),
                at(s * 0.0388, 0.004 + c * 0.0388, -0.063),
                &[(0.0008, 0.0), (0.0008, 0.0065)],
                vec3(0.85, 0.85, 0.85),
                Skin::Plain,
                arm,
            );
        }
        self.turned(
            at(0.0, 0.004, -0.068),
            at(0.0, 0.004, -0.2),
            &[(0.037, 0.0), (0.0425, 0.002), (0.0425, 0.008), (0.040, 0.0095), (0.040, 0.0115), (0.0425, 0.013)],
            vec3(0.62, 0.61, 0.63),
            Skin::Chrome,
            arm,
        );
        self.turned(
            at(0.0, 0.004, -0.081),
            at(0.0, 0.004, -0.2),
            &[(0.0425, 0.0), (0.0425, 0.036)],
            STEEL * 0.8,
            Skin::Knurl,
            arm,
        );
        self.turned(
            at(0.0, 0.004, -0.117),
            at(0.0, 0.004, -0.2),
            &[(0.0425, 0.0), (0.0390, 0.004), (0.0170, 0.004), (0.0150, 0.001)],
            vec3(0.62, 0.61, 0.63),
            Skin::Chrome,
            arm,
        );

        // The headshell, angled inward, held by a nut.
        let aim = vec3(-SHELL.sin(), -0.055, SHELL.cos()).normalize();
        self.turned(
            end - aim * 0.002,
            end + aim,
            &[(0.0125, 0.0), (0.0170, 0.001), (0.0170, 0.022), (0.0135, 0.024)],
            STEEL * 0.75,
            Skin::Knurl,
            arm,
        );
        self.turned(
            end + aim * 0.022,
            end + aim,
            &[(0.0110, 0.0), (0.0110, 0.012), (0.0, 0.012)],
            steel,
            Skin::Chrome,
            arm,
        );
        let shell = |along: f32, y: f32, across: f32| Put {
            at: end + aim * along + vec3(SHELL.cos(), 0.0, SHELL.sin()) * across + vec3(0.0, y, 0.0),
            yaw: -SHELL,
            lean: 0.0,
        };
        let dark = vec3(0.045, 0.044, 0.050);
        self.block(shell(0.044, -0.006, 0.0), vec3(0.020, 0.010, 0.028), 0.003, dark, Skin::Cast, arm);
        self.block(shell(0.100, 0.000, 0.0), vec3(0.046, 0.0060, 0.100), 0.0026, dark, Skin::Cast, arm);
        for x in [-0.0125, 0.0125] {
            // Slots, and the screws in them.
            self.block(
                shell(0.100, 0.0056, x),
                vec3(0.0050, 0.0008, 0.052),
                0.0003,
                vec3(0.004, 0.004, 0.004),
                Skin::Rubber,
                arm,
            );
            self.lathe(
                shell(0.106, 0.0060, x),
                &[(0.0056, 0.0), (0.0056, 0.0034), (0.0046, 0.0042), (0.0, 0.0042)],
                false,
                vec3(0.70, 0.66, 0.55),
                Skin::Chrome,
                arm,
            );
        }
        let lift = [
            shell(0.128, 0.004, 0.022).at,
            shell(0.132, 0.004, 0.036).at,
            shell(0.140, 0.008, 0.048).at,
            shell(0.146, 0.015, 0.056).at,
        ];
        self.tube(&lift, 0.0026, steel, Skin::Chrome, arm);
        // The cartridge, its wires, and the needle.
        self.block(
            shell(0.104, -0.0195, 0.0),
            vec3(0.038, 0.0195, 0.060),
            0.0025,
            vec3(0.018, 0.017, 0.020),
            Skin::Rubber,
            arm,
        );
        self.block(
            shell(0.118, -0.0245, 0.0),
            vec3(0.026, 0.0085, 0.044),
            0.0020,
            vec3(0.86, 0.70, 0.05),
            Skin::Plain,
            arm,
        );
        self.block(
            shell(0.1355, -0.0190, 0.0),
            vec3(0.030, 0.0140, 0.0030),
            0.0010,
            vec3(0.80, 0.78, 0.74),
            Skin::Plain,
            arm,
        );
        for (i, color) in
            [vec3(0.70, 0.05, 0.04), vec3(0.75, 0.72, 0.68), vec3(0.05, 0.30, 0.09), vec3(0.05, 0.12, 0.50)]
                .into_iter()
                .enumerate()
        {
            let x = (i as f32 - 1.5) * 0.0068;
            let wire = [
                shell(0.036, -0.004, x * 0.5).at,
                shell(0.050, -0.016 - 0.002 * i as f32, x * 1.4).at,
                shell(0.064, -0.014, x * 1.2).at,
                shell(0.075, -0.010, x).at,
            ];
            self.tube(&wire, 0.0013, color, Skin::Plain, arm);
        }
        self.tube(
            &[shell(0.126, -0.022, 0.0).at, shell(0.142, -0.0345, 0.0).at],
            0.0011,
            vec3(0.78, 0.77, 0.79),
            Skin::Chrome,
            arm,
        );
        self.tube(
            &[shell(0.142, -0.0335, 0.0).at, shell(0.1425, -0.0385, 0.0).at],
            0.0008,
            vec3(0.9, 0.9, 1.0),
            Skin::Chrome,
            arm,
        );
    }

    fn crate_of_records(&mut self, put: Put) {
        let (w, h, d) = (0.62, 0.40, 0.46);
        let color = vec3(0.62, 0.055, 0.035);
        for z in [-1.0, 1.0] {
            for y in [0.0, 0.17, 0.33] {
                self.block(put.on(0.0, y, z * d / 2.0), vec3(w, 0.055, 0.022), 0.006, color, Skin::Plain, Part::Still);
            }
            for i in 0..5 {
                self.block(
                    put.on((i as f32 / 4.0 - 0.5) * (w - 0.03), 0.0, z * d / 2.0),
                    vec3(0.030, h, 0.020),
                    0.005,
                    color,
                    Skin::Plain,
                    Part::Still,
                );
            }
        }
        for x in [-1.0, 1.0] {
            for y in [0.0, 0.17, 0.33] {
                self.block(put.on(x * w / 2.0, y, 0.0), vec3(0.022, 0.055, d), 0.006, color, Skin::Plain, Part::Still);
            }
        }
        const SLEEVES: [Vec3; 7] = [
            vec3(0.70, 0.62, 0.50),
            vec3(0.60, 0.05, 0.42),
            vec3(0.72, 0.42, 0.05),
            vec3(0.05, 0.05, 0.06),
            vec3(0.62, 0.08, 0.05),
            vec3(0.04, 0.34, 0.36),
            vec3(0.78, 0.74, 0.12),
        ];
        for i in 0..17 {
            let x = (i as f32 / 16.0 - 0.5) * (w - 0.10);
            let lean = -0.05 - 0.10 * (i as f32 * 0.7).sin().abs();
            let place = Put { at: put.point(vec3(x, 0.03, 0.0)), yaw: put.yaw, lean };
            self.block(
                place,
                vec3(0.013, 0.50 + 0.015 * (i as f32 * 2.3).sin(), 0.40),
                0.001,
                SLEEVES[i * 5 % 7],
                Skin::Plain,
                Part::Still,
            );
        }
    }
}

/// Height of the cast top above the case, and its paint.
const DECK_TOP: f32 = 0.143;
const CAST: Vec3 = vec3(0.46, 0.455, 0.475);
/// How far the headshell is angled inward, in radians.
const SHELL: f32 = 0.384;
/// What the arm turns about, and its angles at rest and on the first groove.
pub const ARM_POST: Vec3 = vec3(RECORD.x + 0.545, RECORD.y + 0.0665, RECORD.z - 0.225);
pub const ARM_REST: f32 = 0.05;
pub const ARM_PLAY: f32 = -0.535;

pub fn street() -> Mesh {
    let mut m = Mesh::default();
    m.quad(
        [vec3(-14.0, 6.75, 0.0), vec3(14.0, 6.75, 0.0), vec3(14.0, 0.0, 0.0), vec3(-14.0, 0.0, 0.0)],
        Vec3::Z,
        Skin::Wall,
    );
    m.quad(
        [vec3(-14.0, 0.0, 0.0), vec3(14.0, 0.0, 0.0), vec3(14.0, 0.0, 12.0), vec3(-14.0, 0.0, 12.0)],
        Vec3::Y,
        Skin::Ground,
    );
    // Loudspeakers on both sides.
    let tall = vec3(1.05, 1.45, 0.75);
    let short = vec3(1.05, 0.80, 0.72);
    let left = put(-4.10, 0.0, 0.85).yaw(0.34);
    m.cabinet(left, tall, &[(0.0, 0.42, 0.34), (0.0, 1.08, 0.24)]);
    m.cabinet(left.on(0.03, 1.45, -0.01).yaw(0.42), short, &[(-0.23, 0.40, 0.19), (0.24, 0.40, 0.19)]);
    m.cabinet(put(-5.45, 0.0, 0.62).yaw(0.20), vec3(1.10, 1.05, 0.72), &[(0.0, 0.52, 0.40)]);
    let right = put(6.85, 0.0, 0.80).yaw(-0.36);
    m.cabinet(right, tall, &[(0.0, 0.42, 0.34), (0.0, 1.08, 0.24)]);
    m.cabinet(right.on(-0.02, 1.45, 0.0).yaw(-0.27), tall, &[(0.0, 0.42, 0.34), (0.0, 1.08, 0.24)]);
    m.cabinet(put(8.15, 0.0, 0.62).yaw(-0.22), vec3(1.10, 1.05, 0.72), &[(0.0, 0.52, 0.40)]);
    m.turntable();
    m.crate_of_records(put(1.38, 0.0, 1.55).yaw(0.35));
    m.crate_of_records(put(3.95, 0.0, 1.95).yaw(-0.5));
    for (x, z, color) in [
        (-2.75, 0.62, vec3(0.75, 0.05, 0.50)),
        (-2.58, 0.80, vec3(0.88, 0.78, 0.06)),
        (-2.86, 0.92, vec3(0.80, 0.08, 0.04)),
        (0.35, 0.55, vec3(0.05, 0.42, 0.42)),
        (0.52, 0.42, vec3(0.85, 0.46, 0.04)),
    ] {
        m.can(put(x, 0.0, z), color);
    }
    // One lies on its side.
    m.can(Put { at: vec3(-2.20, 0.036, 1.12), yaw: 0.5, lean: TAU / 4.0 }, vec3(0.86, 0.82, 0.76));
    // One stands on the loudspeaker.
    m.can(left.on(0.30, 2.25, 0.15), vec3(0.80, 0.08, 0.04));
    m.cable(
        &[
            vec3(-3.6, 0.03, 1.1),
            vec3(-2.9, 0.018, 1.75),
            vec3(-1.6, 0.018, 1.45),
            vec3(-0.4, 0.018, 1.95),
            vec3(0.9, 0.018, 2.25),
            vec3(1.9, 0.018, 1.5),
            vec3(2.0, 0.30, 1.12),
        ],
        0.016,
    );
    m.cable(
        &[
            vec3(6.4, 0.03, 1.2),
            vec3(5.2, 0.018, 1.6),
            vec3(3.9, 0.018, 2.5),
            vec3(3.2, 0.018, 1.7),
            vec3(3.1, 0.30, 1.14),
        ],
        0.016,
    );
    // Drain pipes, then lamps on brackets.
    for x in [-7.35, 7.55] {
        m.tube(&[vec3(x, 0.0, 0.10), vec3(x, 6.75, 0.10)], 0.065, vec3(0.13, 0.11, 0.13), Skin::Metal, Part::Still);
        for y in [0.9, 2.7, 4.5] {
            m.lathe(
                put(x, y, 0.10),
                &[(0.065, 0.0), (0.085, 0.0), (0.085, 0.07), (0.065, 0.07)],
                false,
                vec3(0.12, 0.10, 0.12),
                Skin::Metal,
                Part::Still,
            );
        }
    }
    for x in LAMPS {
        m.tube(
            &[vec3(x, 5.75, 0.0), vec3(x, 5.95, 0.35), vec3(x, 5.95, 0.80), vec3(x, 5.78, 1.02)],
            0.022,
            BLACK,
            Skin::Metal,
            Part::Still,
        );
        m.lathe(
            put(x, 5.52, 1.04),
            &[(0.05, 0.27), (0.07, 0.20), (0.24, 0.04), (0.25, 0.0)],
            false,
            vec3(0.10, 0.09, 0.10),
            Skin::Metal,
            Part::Still,
        );
        m.lathe(
            put(x, 5.52, 1.04),
            &[(0.0, 0.03), (0.09, 0.03), (0.09, 0.08)],
            false,
            vec3(1.0, 0.74, 0.42) * 6.0,
            Skin::Lamp,
            Part::Still,
        );
    }
    m
}

/// Positions of the lamps along the wall.
pub const LAMPS: [f32; 3] = [-5.6, 0.2, 5.4];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needle_reaches_the_groove_and_the_rest_is_clear_of_the_platter() {
        let m = street();
        let needle = m
            .vertices
            .iter()
            .filter(|v| v.kind >> 16 == Part::Arm as u32)
            .map(|v| Vec3::from_array(v.pos))
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        assert!((needle.y - RECORD.y).abs() < 0.003, "{} above the record", needle.y - RECORD.y);
        let reach = |turn: f32| {
            let (s, c) = turn.sin_cos();
            let (x, z) = (needle.x - ARM_POST.x, needle.z - ARM_POST.z);
            vec2(ARM_POST.x + x * c + z * s - RECORD.x, ARM_POST.z + z * c - x * s - RECORD.z).length()
        };
        assert!((0.355..0.390).contains(&reach(ARM_PLAY)), "plays at {}", reach(ARM_PLAY));
        assert!(reach(ARM_REST) > 0.52, "rests at {}", reach(ARM_REST));
    }

    #[test]
    fn the_street_is_sound() {
        let m = street();
        assert!(m.vertices.len() < 200_000, "{} points", m.vertices.len());
        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()) && m.indices.len().is_multiple_of(3));
        for v in &m.vertices {
            assert!(v.pos.iter().chain(&v.normal).all(|x| x.is_finite()));
            assert!((Vec3::from_array(v.normal).length() - 1.0).abs() < 0.01, "{:?}", v.normal);
            assert!(v.pos[1] > -0.03, "nothing is under the ground: {:?}", v.pos);
        }
    }
}
