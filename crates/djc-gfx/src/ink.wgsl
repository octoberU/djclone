// Distance functions and flat shading, shared by the artwork and the live shaders. `lay` paints a shape as a flat
// color with an outline. Y points down.

const INK = vec3f(0.045, 0.030, 0.040);
const CREAM = vec3f(0.93, 0.86, 0.74);
const RED = vec3f(0.80, 0.115, 0.075);
const DEEP = vec3f(0.42, 0.045, 0.060);
const OCHRE = vec3f(0.94, 0.62, 0.075);
const ORANGE = vec3f(0.92, 0.33, 0.060);
const MAGENTA = vec3f(0.74, 0.085, 0.58);
const PURPLE = vec3f(0.235, 0.060, 0.330);
const TEAL = vec3f(0.060, 0.470, 0.470);
const ACID = vec3f(0.93, 0.90, 0.13);

fn ihash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn inoise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(ihash(i), ihash(i + vec2f(1.0, 0.0)), u.x), mix(ihash(i + vec2f(0.0, 1.0)), ihash(i + vec2f(1.0, 1.0)), u.x), u.y);
}
fn ifbm(p: vec2f) -> f32 {
    return 0.5 * inoise(p) + 0.27 * inoise(p * 2.13 + 7.1) + 0.15 * inoise(p * 4.31 + 3.7) + 0.08 * inoise(p * 8.7 + 1.3);
}
fn turn(p: vec2f, a: f32) -> vec2f {
    let c = cos(a);
    let s = sin(a);
    return vec2f(p.x * c + p.y * s, p.y * c - p.x * s);
}
fn sbox(p: vec2f, half: vec2f, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
fn sseg(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let pa = p - a;
    let ba = b - a;
    return length(pa - ba * clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0));
}
// A line that tapers from radius ra to rb.
fn staper(p: vec2f, a: vec2f, b: vec2f, ra: f32, rb: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h) - mix(ra, rb, h);
}
fn stri(p: vec2f, a: vec2f, b: vec2f, c: vec2f) -> f32 {
    let e0 = b - a; let e1 = c - b; let e2 = a - c;
    let v0 = p - a; let v1 = p - b; let v2 = p - c;
    let q0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let q1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let q2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let s = sign(e0.x * e2.y - e0.y * e2.x);
    let d = min(min(vec2f(dot(q0, q0), s * (v0.x * e0.y - v0.y * e0.x)), vec2f(dot(q1, q1), s * (v1.x * e1.y - v1.y * e1.x))), vec2f(dot(q2, q2), s * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}
fn sstar(p0: vec2f, r: f32, points: f32, sharp: f32) -> f32 {
    let an = 3.14159265 / points;
    let a = atan2(p0.x, -p0.y);
    let bn = (fract(a / (2.0 * an) + 0.5) - 0.5) * 2.0 * an;
    let q = length(p0) * vec2f(cos(bn), abs(sin(bn)));
    let tip = vec2f(r, 0.0);
    let dent = r * sharp * vec2f(cos(an), sin(an));
    let e = dent - tip;
    let v = q - tip;
    let d = length(v - e * clamp(dot(v, e) / dot(e, e), 0.0, 1.0));
    return d * sign(e.x * v.y - e.y * v.x) * -1.0;
}
fn sbolt(p: vec2f, s: f32) -> f32 {
    let q = p / s;
    return min(stri(q, vec2f(0.35, -1.0), vec2f(-0.45, 0.12), vec2f(0.12, 0.12)), stri(q, vec2f(-0.35, 1.0), vec2f(0.45, -0.12), vec2f(-0.12, -0.12))) * s;
}
fn sarrow(p: vec2f, a: vec2f, b: vec2f, w: f32) -> f32 {
    let l = length(b - a);
    let d = (b - a) / l;
    let q = vec2f(dot(p - a, d), dot(p - a, vec2f(-d.y, d.x)));
    let shaft = sbox(q - vec2f((l - w * 2.2) * 0.5, 0.0), vec2f((l - w * 2.2) * 0.5, w * mix(0.55, 1.0, clamp(q.x / l, 0.0, 1.0))), 0.0);
    return min(shaft, stri(q, vec2f(l - w * 3.0, -w * 2.4), vec2f(l, 0.0), vec2f(l - w * 3.0, w * 2.4)));
}
fn scrown(p: vec2f, s: f32) -> f32 {
    let q = p / s;
    var d = sbox(q - vec2f(0.0, 0.52), vec2f(0.95, 0.20), 0.04);
    d = min(d, stri(q, vec2f(-0.95, 0.40), vec2f(-1.12, -0.50), vec2f(-0.30, 0.40)));
    d = min(d, stri(q, vec2f(-0.62, 0.40), vec2f(0.0, -0.92), vec2f(0.62, 0.40)));
    d = min(d, stri(q, vec2f(0.95, 0.40), vec2f(1.12, -0.50), vec2f(0.30, 0.40)));
    d = min(d, min(length(q - vec2f(-1.12, -0.58)), min(length(q - vec2f(0.0, -1.02)), length(q - vec2f(1.12, -0.58)))) - 0.13);
    return d * s;
}
fn cover(d: f32, aa: f32) -> f32 {
    return clamp(0.5 - d / aa, 0.0, 1.0);
}
// Halftone: how much of a dot screen of this pitch is ink for a tone from 0 to 1.
fn dots(p: vec2f, pitch: f32, tone: f32, aa: f32) -> f32 {
    let q = turn(p, 0.5) / pitch;
    let d = length(fract(q) - 0.5) - 0.74 * sqrt(clamp(tone, 0.0, 1.0));
    return cover(d * pitch, aa);
}
// A color with an outline of width `w` around it.
fn lay(under: vec4f, d: f32, color: vec3f, w: f32, aa: f32) -> vec4f {
    let line = cover(d - w, aa);
    let body = cover(d, aa);
    var c = mix(under, vec4f(INK, 1.0), line);
    return mix(c, vec4f(color, 1.0), body);
}
fn tone(under: vec4f, d: f32, color: vec3f, amount: f32, aa: f32) -> vec4f {
    return vec4f(mix(under.rgb, color, cover(d, aa) * amount), under.a);
}
// Drips from a horizontal edge at floor_y, at random places.
fn runs(p: vec2f, floor_y: f32, spacing: f32, longest: f32, w: f32) -> f32 {
    let i = floor(p.x / spacing);
    var d = 1e3;
    for (var k = -1.0; k <= 1.0; k += 1.0) {
        let c = i + k;
        let h = ihash(vec2f(c, 91.7));
        if h < 0.42 { continue; }
        let x = (c + 0.5 + 0.6 * (ihash(vec2f(c, 3.1)) - 0.5)) * spacing;
        let l = longest * h * h;
        d = min(d, min(sseg(p, vec2f(x, floor_y - w * 2.0), vec2f(x, floor_y + l)) - w * (0.55 + 0.4 * h), length(p - vec2f(x, floor_y + l)) - w * (0.7 + 0.5 * h)));
    }
    return d;
}
