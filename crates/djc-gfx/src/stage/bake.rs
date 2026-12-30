//! Light that has bounced around the street, and the shadows of the lamps: path traced once and kept beside the
//! artwork. The wall and the ground have it as pictures, everything else in its vertices.

use super::models::{LAMPS, Mesh, Part, Skin};
use anyhow::{Context, Result, ensure};
use djc_ui::{Vec3, vec3};
use std::f32::consts::TAU;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Size of the pictures: first the rows of the wall, then those of the ground.
pub const SIZE: (u32, u32) = (768, 512);
const WALL_ROWS: u32 = 192;
/// Raise this when the computation here changes, to discard kept results.
const VERSION: u64 = 2;
const RAYS: u32 = 192;
const BOUNCES: u32 = 3;

/// For one point: light from everywhere but the lamps and the moon with how open the place is, and how much of each
/// lamp it sees.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Light {
    pub around: [u16; 4],
    pub lamps: [u8; 4],
}

pub struct Baked {
    pub corners: Vec<Light>,
    pub picture: Vec<Light>,
}

/// The mural as light, from the top left.
pub struct Paint<'a> {
    pub size: (usize, usize),
    pub colors: &'a [[f32; 3]],
}

/// To half precision floating point. Only for light: negative values and tiny ones become 0.
fn half(v: f32) -> u16 {
    let bits = v.clamp(0.0, 60000.0).to_bits();
    let exponent = (bits >> 23) as i32 - 112;
    if exponent <= 0 { 0 } else { (exponent as u16) << 10 | (bits >> 13 & 0x3ff) as u16 }
}

pub fn load(dir: &Path, mesh: &Mesh, paint: Paint) -> Baked {
    let file = dir.join("light.bin");
    let bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
    let hash =
        bytes.as_chunks::<4>().0.iter().fold(0xcbf29ce484222325u64 ^ VERSION, |h, b| {
            (h ^ u32::from_le_bytes(*b) as u64).wrapping_mul(0x100000001b3)
        });
    let hash = paint.colors.iter().flatten().fold(hash, |h, v| (h ^ (v * 255.0) as u64).wrapping_mul(0x100000001b3));
    read(&file, hash, mesh.vertices.len()).unwrap_or_else(|_| {
        log::info!("working out the light in the street");
        let made = bake(mesh, paint);
        if let Err(e) = write(&file, hash, &made) {
            log::warn!("the light could not be kept: {e:#}");
        }
        made
    })
}

fn read(file: &Path, hash: u64, corners: usize) -> Result<Baked> {
    let bytes = std::fs::read(file)?;
    let (head, rest) = bytes.split_first_chunk::<8>().context("empty")?;
    let each = size_of::<Light>();
    // The last digits of `sin` and `cos` depend on the system. The file is made on Windows, and is right for the others too.
    let fits = u64::from_le_bytes(*head) == hash || cfg!(not(windows));
    ensure!(fits && rest.len() == (corners + (SIZE.0 * SIZE.1) as usize) * each, "made for something else");
    let mut all: Vec<Light> = rest.chunks_exact(each).map(bytemuck::pod_read_unaligned).collect();
    let picture = all.split_off(corners);
    Ok(Baked { corners: all, picture })
}

fn write(file: &Path, hash: u64, made: &Baked) -> Result<()> {
    std::fs::create_dir_all(file.parent().context("a folder")?)?;
    let bytes =
        [&hash.to_le_bytes(), bytemuck::cast_slice(&made.corners), bytemuck::cast_slice(&made.picture)].concat();
    // Renamed when complete, so half a file never has the right name.
    let part = file.with_extension("part");
    std::fs::write(&part, bytes)?;
    Ok(std::fs::rename(part, file)?)
}

struct Random(u32);
impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16777216.0
    }
    /// A random direction around `n`, cosine weighted.
    fn above(&mut self, n: Vec3) -> Vec3 {
        let (r, a) = (self.next().sqrt(), self.next() * TAU);
        let side = n.cross(if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y }).normalize();
        (side * (r * a.cos()) + side.cross(n) * (r * a.sin()) + n * (1.0 - r * r).max(0.0).sqrt()).normalize()
    }
}

struct Face {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    color: Vec3,
    skin: u32,
}

struct Node {
    low: Vec3,
    high: Vec3,
    /// Index of the first face and their count. With a count of 0, `first` is the second child; the first child is the
    /// next node.
    first: u32,
    count: u32,
}

struct World<'a> {
    faces: Vec<Face>,
    nodes: Vec<Node>,
    paint: Paint<'a>,
}

impl<'a> World<'a> {
    fn new(mesh: &Mesh, paint: Paint<'a>) -> Self {
        let mut faces: Vec<Face> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|f| {
                let [a, b, c] = f.map(|i| mesh.vertices[i as usize].at());
                let v = &mesh.vertices[f[0] as usize];
                Face { a, ab: b - a, ac: c - a, color: v.color(), skin: v.skin() }
            })
            .filter(|f| f.ab.cross(f.ac).length() > 1e-9)
            .collect();
        let mut nodes = vec![];
        Self::split(&mut faces, 0, &mut nodes);
        Self { faces, nodes, paint }
    }

    fn split(faces: &mut [Face], from: u32, nodes: &mut Vec<Node>) {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut l, mut h) = (low, high);
        let middle = |f: &Face| f.a + (f.ab + f.ac) / 3.0;
        for f in faces.iter() {
            for p in [f.a, f.a + f.ab, f.a + f.ac] {
                (low, high) = (low.min(p), high.max(p));
            }
            (l, h) = (l.min(middle(f)), h.max(middle(f)));
        }
        let me = nodes.len();
        nodes.push(Node { low, high, first: from, count: faces.len() as u32 });
        let wide = h - l;
        if faces.len() <= 4 || wide.max_element() < 1e-6 {
            return;
        }
        let axis = if wide.x >= wide.max_element() {
            0
        } else if wide.y >= wide.max_element() {
            1
        } else {
            2
        };
        let at = faces.len() / 2;
        faces.select_nth_unstable_by(at, |a, b| middle(a)[axis].total_cmp(&middle(b)[axis]));
        let (left, right) = faces.split_at_mut(at);
        Self::split(left, from, nodes);
        nodes[me].count = 0;
        nodes[me].first = nodes.len() as u32;
        Self::split(right, from + at as u32, nodes);
    }

    /// The nearest face along a ray, up to a distance. `any` returns the first one found instead.
    fn hit(&self, from: Vec3, dir: Vec3, most: f32, any: bool) -> Option<(f32, &Face)> {
        let inverse = dir.recip();
        let (mut best, mut found) = (most, None);
        let mut stack = [0u32; 48];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let i = stack[top] as usize;
            let n = &self.nodes[i];
            let (a, b) = ((n.low - from) * inverse, (n.high - from) * inverse);
            let near = a.min(b).max_element().max(0.0);
            if near > a.max(b).min_element() || near > best {
                continue;
            }
            if n.count == 0 {
                stack[top] = n.first;
                stack[top + 1] = i as u32 + 1;
                top += 2;
                continue;
            }
            for f in &self.faces[n.first as usize..(n.first + n.count) as usize] {
                let p = dir.cross(f.ac);
                let det = f.ab.dot(p);
                if det.abs() < 1e-12 {
                    continue;
                }
                let t = from - f.a;
                let u = t.dot(p) / det;
                let q = t.cross(f.ab);
                let v = dir.dot(q) / det;
                let d = f.ac.dot(q) / det;
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && d > 1e-4 && d < best {
                    (best, found) = (d, Some((d, f)));
                    if any {
                        return found;
                    }
                }
            }
        }
        found
    }

    fn color(&self, f: &Face, p: Vec3) -> Vec3 {
        if f.skin == Skin::Lamp as u32 {
            return Vec3::ZERO;
        }
        if f.skin == Skin::Wall as u32 {
            if p.x.abs() > 9.0 {
                return vec3(0.13, 0.055, 0.042);
            }
            let (w, h) = self.paint.size;
            let at = |v: f32, n: usize| ((v * n as f32) as usize).min(n - 1);
            return Vec3::from_array(self.paint.colors[at(1.0 - p.y / 6.75, h) * w + at(p.x / 18.0 + 0.5, w)]) * 0.80;
        }
        if f.skin == Skin::Ground as u32 { vec3(0.046, 0.042, 0.050) } else { f.color.min(Vec3::splat(0.75)) * 0.85 }
    }

    /// Share of a lamp visible from a place, as it has an area.
    fn lamp(&self, i: usize, p: Vec3, r: &mut Random, rays: u32) -> f32 {
        let mut seen = 0;
        for _ in 0..rays {
            let (a, d) = (r.next() * TAU, r.next().sqrt() * 0.11);
            let to = vec3(LAMPS[i] + a.cos() * d, 5.47, 1.04 + a.sin() * d) - p;
            let far = to.length();
            seen += self.hit(p, to / far, far, true).is_none() as u32;
        }
        seen as f32 / rays as f32
    }

    /// Direct light from the moon and the lamps.
    fn direct(&self, p: Vec3, n: Vec3, r: &mut Random) -> Vec3 {
        let sun = vec3(0.36, 0.42, 0.83).normalize();
        let mut c = Vec3::ZERO;
        if n.dot(sun) > 0.0 && self.hit(p, sun, 60.0, true).is_none() {
            c += vec3(0.40, 0.33, 0.52) * n.dot(sun);
        }
        for (i, x) in LAMPS.into_iter().enumerate() {
            // Same formula as in `stage.wgsl`.
            let to = vec3(x, 5.50, 1.04) - p;
            let d2 = to.length_squared();
            let l = to / d2.sqrt();
            let cone = ((l.y - 0.42) / 0.48).clamp(0.0, 1.0);
            let power = n.dot(l).max(0.0) * cone * cone * (3.0 - 2.0 * cone) * 17.0 / (d2 + 1.5);
            if power > 0.001 {
                c += vec3(1.0, 0.66, 0.36) * power * self.lamp(i, p, r, 1);
            }
        }
        c
    }

    fn sky(dir: Vec3) -> Vec3 {
        // The night sky, and lit windows across the street.
        vec3(0.075, 0.040, 0.058).lerp(vec3(0.085, 0.075, 0.170), (dir.y * 0.5 + 0.5).clamp(0.0, 1.0))
            * (1.0 + 0.5 * dir.z.max(0.0))
    }

    fn light(&self, p: Vec3, n: Vec3, seed: u32) -> [f32; 7] {
        let mut r = Random(seed.wrapping_mul(0x9e37_79b9) | 1);
        (0..4).for_each(|_| _ = r.next());
        let from = p + n * 2e-3;
        let (mut sum, mut free) = (Vec3::ZERO, 0.0);
        for _ in 0..RAYS {
            let (mut at, mut dir, mut left) = (from, r.above(n), Vec3::ONE);
            for bounce in 0..BOUNCES {
                let Some((d, f)) = self.hit(at, dir, 60.0, false) else {
                    sum += left * Self::sky(dir);
                    free += (bounce == 0) as u32 as f32;
                    break;
                };
                if bounce == 0 {
                    free += (d / 1.2).min(1.0) * 0.9;
                }
                let up = f.ab.cross(f.ac).normalize();
                let up = if up.dot(dir) > 0.0 { -up } else { up };
                at = at + dir * d + up * 1e-3;
                left *= self.color(f, at);
                sum += left * self.direct(at, up, &mut r);
                dir = r.above(up);
            }
        }
        let c = sum / RAYS as f32;
        let lamps: [f32; 3] = std::array::from_fn(|i| self.lamp(i, from, &mut r, 24));
        [c.x, c.y, c.z, free / RAYS as f32, lamps[0], lamps[1], lamps[2]]
    }
}

/// Computes many things in parallel, leaving a quarter of the processor free.
fn many<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let workers = (threads - threads / 4).max(1);
    let next = AtomicUsize::new(0);
    const BATCH: usize = 256;
    let mut parts: Vec<(usize, Vec<T>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..workers)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = vec![];
                    loop {
                        let from = next.fetch_add(BATCH, Ordering::Relaxed);
                        if from >= count {
                            return mine;
                        }
                        mine.push((from, (from..(from + BATCH).min(count)).map(&make).collect()));
                    }
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("baking")).collect()
    });
    parts.sort_by_key(|p| p.0);
    parts.into_iter().flat_map(|p| p.1).collect()
}

fn bake(mesh: &Mesh, paint: Paint) -> Baked {
    let world = World::new(mesh, paint);
    let (w, h) = SIZE;
    let place = |x: i32, y: i32| {
        let across = (x as f32 + 0.5) / w as f32 * 28.0 - 14.0;
        if y < WALL_ROWS as i32 {
            (vec3(across, (y as f32 + 0.5) / WALL_ROWS as f32 * 6.75, 0.0), Vec3::Z)
        } else {
            (vec3(across, 0.0, ((y - WALL_ROWS as i32) as f32 + 0.5) / (h - WALL_ROWS) as f32 * 12.0), Vec3::Y)
        }
    };
    let raw = many((w * h) as usize, |i| {
        let (p, n) = place((i as u32 % w) as i32, (i as u32 / w) as i32);
        world.light(p, n, i as u32 + 1)
    });
    // Denoise. Neighbours that differ a lot in openness are across an edge, and barely count.
    let calm = |from: &[[f32; 7]]| {
        many(from.len(), |i| {
            let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
            let rows = if y < WALL_ROWS as i32 { 0..WALL_ROWS as i32 } else { WALL_ROWS as i32..h as i32 };
            let me = from[i];
            let (mut sum, mut weight) = ([0.0; 7], 0.0);
            for dy in -2..=2i32 {
                for dx in -2..=2i32 {
                    let (u, v) = (x + dx, y + dy);
                    if !(0..w as i32).contains(&u) || !rows.contains(&v) {
                        continue;
                    }
                    let it = &from[(v as u32 * w + u as u32) as usize];
                    let k = (-((dx * dx + dy * dy) as f32) * 0.22 - ((it[3] - me[3]) * 9.0).powi(2)).exp();
                    weight += k;
                    (0..7).for_each(|c| sum[c] += it[c] * k);
                }
            }
            sum.map(|v| v / weight)
        })
    };
    let picture = calm(&calm(&raw));

    // Vertices with the same place and direction share their light.
    let mut same = std::collections::HashMap::new();
    let mut places = vec![];
    let which: Vec<usize> = mesh
        .vertices
        .iter()
        .map(|v| {
            // The platter turns, so its vertices get the average of their whole ring.
            let key = if v.part() == Part::Platter as u32 { v.ring() } else { v.key() };
            *same.entry((v.part(), key)).or_insert_with(|| {
                places.push(vec![]);
                places.len() - 1
            })
        })
        .collect();
    for (v, &i) in mesh.vertices.iter().zip(&which) {
        if places[i].len() < 12 && (v.part() == Part::Platter as u32 || places[i].is_empty()) {
            places[i].push((v.at(), v.normal()));
        }
    }
    let corners = many(places.len(), |i| {
        let all: Vec<[f32; 7]> =
            places[i].iter().enumerate().map(|(k, &(p, n))| world.light(p, n, (i * 16 + k) as u32 + 77)).collect();
        std::array::from_fn(|c| all.iter().map(|l| l[c]).sum::<f32>() / all.len() as f32)
    });
    let pack = |l: &[f32; 7]| Light {
        around: [half(l[0]), half(l[1]), half(l[2]), half(l[3])],
        lamps: [l[4], l[5], l[6], 0.0].map(|v| (v * 255.0 + 0.5) as u8),
    };
    Baked { corners: which.iter().map(|&i| pack(&corners[i])).collect(), picture: picture.iter().map(pack).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_numbers_hold_light() {
        assert_eq!([0.0, 1.0, 0.5, 2.0].map(half), [0, 0x3c00, 0x3800, 0x4000]);
        assert_eq!(half(-1.0), 0);
    }

    #[test]
    fn rays_find_the_street() {
        let mesh = super::super::models::street();
        let world = World::new(&mesh, Paint { size: (1, 1), colors: &[[0.5; 3]] });
        let (d, f) = world.hit(vec3(0.0, 3.0, 5.0), Vec3::NEG_Z, 60.0, false).expect("the wall");
        assert!((d - 5.0).abs() < 1e-3 && f.skin == Skin::Wall as u32);
        // Look straight at every tenth face from just outside.
        for f in world.faces.iter().step_by(10) {
            let (m, n) = (f.a + (f.ab + f.ac) / 3.0, f.ab.cross(f.ac).normalize());
            let (d, _) = world.hit(m + n * 0.01, -n, 0.02, false).expect("a face");
            assert!(d <= 0.0101);
        }
        // Right beside the case is less open than out in the street.
        let dark = world.light(vec3(2.65, 0.0, 2.13), Vec3::Y, 1);
        let open = world.light(vec3(-0.5, 0.0, 4.5), Vec3::Y, 2);
        assert!(dark[3] < 0.75 && open[3] > 0.9, "{} and {}", dark[3], open[3]);
    }
}
