// The street behind the menus. Appended to `ink.wgsl`.

struct Globals {
    view: mat4x4f,
    sun: mat4x4f,
    platter: mat4x4f,
    arm: mat4x4f,
    eye: vec4f,    // w: time
    tint: vec4f,   // w: how much of a night it is, 0 to 1
    label: vec4f,
    how: vec4f,    // light, softness, beat, turn of the record
    lamps: vec4f,  // w: frame number
    back: mat4x4f, // inverse of `view`
    before: mat4x4f,
    past: vec4f,   // is there a last frame, size of the picture in pixels, shutter time relative to the frame time
}
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var mural: texture_2d<f32>;
@group(0) @binding(2) var art: sampler;
@group(0) @binding(3) var shade: texture_depth_2d;
@group(0) @binding(4) var closer: sampler_comparison;

@group(0) @binding(5) var noise: texture_2d<f32>;
@group(0) @binding(6) var repeating: sampler;
// Baked by `bake.rs`: bounced light with openness in w, and how much of each lamp a place sees.
@group(0) @binding(7) var bounced_map: texture_2d<f32>;
@group(0) @binding(8) var lamped_map: texture_2d<f32>;
var<private> bounced: vec4f = vec4f(0.05, 0.04, 0.07, 1.0);
var<private> lamped: vec4f = vec4f(1.0);

// The same as `inoise` and `ifbm`, but from a texture, which is much cheaper.
fn vary(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    return textureSampleLevel(noise, repeating, (i + f * f * (3.0 - 2.0 * f) + 0.5) / 256.0, 0.0).r;
}
fn clouds(p: vec2f) -> f32 {
    return 0.5 * vary(p) + 0.27 * vary(p * 2.13 + 7.1) + 0.15 * vary(p * 4.31 + 3.7) + 0.08 * vary(p * 8.7 + 1.3);
}

struct Seen {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec3f,
    @location(4) @interpolate(flat) skin: u32,
    // Position on the model itself, before it moved.
    @location(5) own: vec3f,
    @location(6) bounced: vec4f,
    @location(7) lamped: vec4f,
}

const SUN = vec3f(0.36, 0.42, 0.83);

struct Placed { world: vec3f, normal: vec3f }
fn placed(pos: vec3f, normal: vec3f, kind: u32) -> Placed {
    let part = kind >> 16u;
    if part == 1u { return Placed((g.platter * vec4f(pos, 1.0)).xyz, (g.platter * vec4f(normal, 0.0)).xyz); }
    if part == 2u { return Placed((g.arm * vec4f(pos, 1.0)).xyz, (g.arm * vec4f(normal, 0.0)).xyz); }
    // Loudspeaker cones jump forward with the kick.
    if (kind & 0xffffu) == 8u { return Placed(pos + vec3f(0.0, 0.0, 0.014 * g.how.z), normal); }
    return Placed(pos, normal);
}

@vertex
fn vs(@location(0) pos: vec3f, @location(1) normal: vec3f, @location(2) uv: vec2f, @location(3) color: vec3f, @location(4) kind: u32, @location(5) around: vec4f, @location(6) lamps: vec4f) -> Seen {
    let p = placed(pos, normal, kind);
    return Seen(g.view * vec4f(p.world, 1.0), p.world, p.normal, uv, color, kind & 0xffffu, pos, around, lamps);
}
@vertex
fn occlude(@location(0) pos: vec3f, @location(4) kind: u32) -> @builtin(position) vec4f {
    return g.sun * vec4f(placed(pos, vec3f(0.0, 1.0, 0.0), kind).world, 1.0);
}

fn shadow(p: vec3f, n: vec3f, at: vec2f) -> f32 {
    let q = g.sun * vec4f(p + n * 0.018, 1.0);
    let uv = q.xy * vec2f(0.5, -0.5) + 0.5;
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return 1.0; }
    // Samples on a spiral, rotated per pixel, blur the edge without banding.
    let a = 6.2831853 * fract(52.9829189 * fract(dot(at + 5.588238 * g.lamps.w, vec2f(0.06711056, 0.00583715))));
    var sum = 0.0;
    for (var i = 0; i < 12; i++) {
        let r = sqrt((f32(i) + 0.5) / 12.0) * 0.0032;
        let t = a + f32(i) * 2.39996;
        sum += textureSampleCompareLevel(shade, closer, uv + r * vec2f(cos(t), sin(t)), q.z - 0.0012);
    }
    return sum / 12.0;
}

fn ggx(n: vec3f, v: vec3f, l: vec3f, rough: f32) -> f32 {
    let h = normalize(v + l);
    let a = rough * rough;
    let nh = max(dot(n, h), 0.0);
    let d = nh * nh * (a * a - 1.0) + 1.0;
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-3);
    return a * a / (3.14159 * d * d) * nl / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
}

// A lamp under its shade: a cone of warm light. Direction and strength.
fn lamp(i: i32, p: vec3f) -> vec4f {
    let at = vec3f(g.lamps[i], 5.50, 1.04);
    let to = at - p;
    let d2 = dot(to, to);
    let l = to / sqrt(d2);
    // The first lamp flickers.
    var steady = 1.0;
    if i == 0 { steady = 1.0 - 0.75 * step(0.86, ihash(vec2f(floor(g.eye.w * 14.0), 2.0))) * step(0.72, vary(vec2f(g.eye.w * 0.35, 5.0))); }
    return vec4f(l, steady * smoothstep(0.42, 0.90, l.y) * mix(17.0, 1.6, g.tint.w) / (d2 + 1.5));
}
const WARM = vec3f(1.0, 0.66, 0.36);

// The second light is orange in the evening, and a cold blue at night.
fn other_hue() -> vec3f { return mix(vec3f(1.0, 0.36, 0.05), vec3f(0.10, 0.22, 0.85), g.tint.w); }

// Two moving heads behind the camera.
fn beamer(i: i32, p: vec3f) -> f32 {
    let t = g.eye.w * 0.37 + f32(i) * 2.6;
    let aim = vec2f(6.2 * sin(t * (1.0 + 0.23 * f32(i))), 3.1 + 1.5 * cos(t * 1.31));
    let from_ = vec3f(select(-7.0, 7.0, i == 1), 5.5, 9.0);
    let axis = normalize(vec3f(aim, 0.0) - from_);
    let to = normalize(p - from_);
    let off = length(cross(axis, to));
    return smoothstep(0.155, 0.120, off) * (0.75 + 0.25 * smoothstep(0.06, 0.13, off));
}

fn lit(p: vec3f, n: vec3f, v: vec3f, base: vec3f, metal: f32, rough: f32, open: f32) -> vec3f {
    let f0 = mix(vec3f(0.04), base, metal);
    let flat_ = base * (1.0 - metal);
    // Bounced light.
    var c = flat_ * bounced.rgb * 1.25;
    let l = normalize(SUN);
    c += (flat_ * max(dot(n, l), 0.0) + f0 * ggx(n, v, l, rough) * 3.0) * mix(vec3f(0.40, 0.33, 0.52), vec3f(0.035, 0.055, 0.140), g.tint.w) * open;
    for (var i = 0; i < 3; i++) {
        var w = lamp(i, p);
        w.w *= lamped[i];
        c += (flat_ * max(dot(n, w.xyz), 0.0) + f0 * ggx(n, v, w.xyz, rough) * 3.0) * WARM * w.w;
    }
    let hues = array<vec3f, 2>(g.tint.rgb, other_hue());
    for (var i = 0; i < 2; i++) {
        let from_ = normalize(vec3f(select(-7.0, 7.0, i == 1), 5.5, 9.0) - p);
        c += (flat_ * max(dot(n, from_), 0.0) + f0 * ggx(n, v, from_, rough) * 3.0) * mix(hues[i], vec3f(0.62), 0.55 * metal) * beamer(i, p) * (0.95 + 1.1 * g.how.z) * mix(0.35, 1.0, bounced.a);
        // Rim light from the spotlights.
        let side = normalize(vec3f(select(-1.0, 1.0, i == 1), 0.35, 0.10));
        c += (flat_ * 0.30 + f0 * mix(1.3, 0.55, metal)) * mix(hues[i], vec3f(0.50), 0.45 * metal) * pow(max(dot(n, side), 0.0), 2.0) * 0.55 * bounced.a;
        // Bounced light from the spotlights.
        c += flat_ * hues[i] * 0.035 * (0.5 + g.how.z) * bounced.a;
    }
    return c;
}

// One brick: height, how much it is joint, how much paint has come off, its index, and its tilt.
struct Brick { height: f32, joint: f32, gone: f32, cell: vec2f, slope: vec2f }
fn brick(p: vec2f) -> Brick {
    let size = vec2f(0.235, 0.078);
    // Uneven rows, and bricks of different widths.
    let sag = vec2f(vary(p * vec2f(0.9, 3.1)), vary(p * vec2f(1.3, 2.3) + 50.0)) - 0.5;
    let q = p + sag * vec2f(0.026, 0.020);
    let row = floor(q.y / size.y);
    let x = q.x / size.x + 0.5 * (row % 2.0) + 0.10 * sin(row * 7.7);
    var i = floor(x);
    let j0 = 0.20 * (ihash(vec2f(i, row + 0.5)) - 0.5);
    let j1 = 0.20 * (ihash(vec2f(i + 1.0, row + 0.5)) - 0.5);
    var lo = i + j0;
    var hi = i + 1.0 + j1;
    if x < lo { hi = lo; i -= 1.0; lo = i + 0.20 * (ihash(vec2f(i, row + 0.5)) - 0.5); }
    else if x > hi { lo = hi; i += 1.0; hi = i + 1.0 + 0.20 * (ihash(vec2f(i + 1.0, row + 0.5)) - 0.5); }
    let cell = vec2f(i, row);
    let own = ihash(cell);
    let other = ihash(cell + 91.7);
    let half_ = vec2f((hi - lo) * 0.5 * size.x, size.y * 0.5);
    let c = vec2f((x - 0.5 * (lo + hi)) * size.x, (fract(q.y / size.y) - 0.5) * size.y);
    // Chipped edges, and a few missing corners.
    let bite = vary(p * 48.0) * 0.006 + vary(p * 17.0 + 9.0) * 0.007 + 0.006 * smoothstep(0.70, 0.95, other);
    let e = -(sbox(c, half_ - 0.011, 0.0) - 0.011) - bite + 0.004;
    let joint = 1.0 - smoothstep(0.0, 0.0085, e);
    // Paint comes off more at random spots, at joints and near the ground.
    let chips = clouds(p * 1.55 + 4.0) + 0.24 * (vary(p * 21.0) - 0.5) + 0.10 * (vary(p * 63.0) - 0.5) + 0.16 * (own - 0.5) + 0.05 * joint + 0.10 * smoothstep(1.3, 0.0, p.y);
    let bare = max(smoothstep(0.605, 0.835, chips), smoothstep(0.975, 0.980, other));
    // A few bricks are sunk in or stand out.
    let sunk = (own - 0.5) * 0.010 - 0.022 * step(0.988, own);
    let slope = (vec2f(ihash(cell + 13.0), ihash(cell + 29.0)) - 0.5) * 0.26;
    return Brick(sunk + dot(c, slope) - joint * 0.013 + 0.0045 * clouds(p * 23.0), joint, bare, cell, slope);
}

// Height including the coats of paint, which are thick enough to have edges.
fn relief(b: Brick) -> f32 {
    return b.height - 0.0030 * smoothstep(0.16, 0.24, b.gone) - 0.0022 * smoothstep(0.33, 0.43, b.gone);
}

struct Wall { color: vec3f, slope: vec2f, bare: f32 }
fn wall(p: vec2f, blur: f32) -> Wall {
    let b = brick(p);
    let own = ihash(b.cell);
    let tone_ = ihash(b.cell + 57.0);
    let near = clamp(2.2 - blur * 0.8, 0.0, 1.0);
    // Clay in many shades, with pale mortar between.
    let clay = mix(mix(vec3f(0.250, 0.080, 0.052), vec3f(0.150, 0.052, 0.045), tone_), vec3f(0.300, 0.150, 0.092), step(0.86, own)) * (0.65 + 0.7 * clouds(p * 9.0));
    let mortar = vec3f(0.235, 0.215, 0.200) * (0.55 + 0.7 * vary(p * 70.0));
    let raw = mix(clay, mortar, b.joint * near);
    // Two layers of paint: the mural, and an older one below it.
    let uv = vec2f(p.x / 18.0 + 0.5, 1.0 - p.y / 6.75);
    let shown = textureSampleLevel(mural, art, uv, blur).rgb;
    let fresh = shown * sqrt(shown);
    let older = mix(vec3f(0.27, 0.24, 0.20), vec3f(0.085, 0.135, 0.145), smoothstep(0.45, 0.55, vary(p * 0.55 + 8.0))) * (0.75 + 0.4 * clouds(p * 7.0));
    let beside = smoothstep(8.85, 9.05, abs(p.x) + 0.10 * (vary(p * 9.0) - 0.5));
    // In places the paint has filled the joints, elsewhere they are open.
    let open = smoothstep(0.36, 0.66, clouds(p * 0.95 + 31.0) + 0.25 * (vary(vec2f(b.cell.x * 0.7, b.cell.y * 1.9)) - 0.5));
    var c = fresh * (0.74 + 0.36 * own) * (0.86 + 0.22 * clouds(p * 14.0)) * mix(1.0, mix(0.86, 0.34, open), b.joint * near);
    // Streaks from rain.
    c *= 1.0 - 0.34 * smoothstep(0.52, 0.85, vary(vec2f(p.x * 5.5, p.y * 0.30)) * 0.7 + 0.3 * clouds(p * 2.0));
    let primer = max(smoothstep(0.16, 0.24, b.gone), beside);
    let brick_ = max(smoothstep(0.33, 0.43, b.gone), beside);
    // The rim of a flake catches light.
    let rim = smoothstep(0.10, 0.16, b.gone) * (1.0 - primer) * near;
    c = mix(c * (1.0 + 0.25 * rim), older * mix(1.0, 0.5, b.joint * near), primer);
    c = mix(c, raw, brick_);
    // A long crack with branches.
    let crack = abs(clouds(p * vec2f(0.75, 0.55) + 19.0) - 0.5 + 0.035 * (vary(p * 11.0) - 0.5));
    c *= 1.0 - 0.75 * smoothstep(0.0042, 0.0012, crack) * smoothstep(0.40, 0.60, vary(p * 0.6 + 3.0)) * near;
    // Wet and dirty near the ground.
    c *= mix(0.36, 1.0, smoothstep(0.0, 1.1, p.y + 0.5 * clouds(p * 3.0)));
    return Wall(c, b.slope, brick_);
}

// Reflection in a puddle: the wall, or a loudspeaker in front of it.
fn mirrored(p: vec3f, r: vec3f, blur: f32) -> vec3f {
    if r.z > -0.02 { return vec3f(0.02, 0.012, 0.030); }
    let boxes = array<vec4f, 5>(vec4f(-4.10, 0.85, 0.52, 2.25), vec4f(-5.45, 0.62, 0.55, 1.05), vec4f(6.85, 0.80, 0.52, 2.90), vec4f(8.15, 0.62, 0.55, 1.05), vec4f(2.65, 1.62, 0.65, 1.02));
    var dark = 0.0;
    for (var i = 0; i < 5; i++) {
        let b = boxes[i];
        let t = (b.y + 0.36 - p.z) / r.z;
        if t < 0.0 { continue; }
        let h = p + r * t;
        let e = 0.03 + 0.05 * t;
        dark = max(dark, smoothstep(b.z + e, b.z - e, abs(h.x - b.x)) * smoothstep(b.w + e, b.w - e, h.y));
    }
    let t = -p.z / r.z;
    let h = p + r * t;
    let w = wall(h.xy, blur + clamp(t * 0.7, 0.0, 3.5));
    var c = w.color * 0.17;
    for (var i = 0; i < 3; i++) {
        let l = lamp(i, h);
        c += w.color * WARM * l.w * max(l.z, 0.0);
        // The bulb itself, stretched by the ripples.
        let to = normalize(vec3f(g.lamps[i], 5.45, 1.04) - p);
        c += WARM * 2.4 * pow(max(dot(normalize(r * vec3f(1.0, 0.55, 1.0)), normalize(to * vec3f(1.0, 0.55, 1.0))), 0.0), 900.0);
    }
    c += w.color * (g.tint.rgb * beamer(0, h) + other_hue() * beamer(1, h)) * (0.8 + g.how.z);
    return mix(c, vec3f(0.010, 0.008, 0.012), dark * 0.93) * smoothstep(7.4, 6.2, h.y);
}

// Reflection in polished things: the painted wall, the sky, and two lit windows across the street.
fn around(p: vec3f, r: vec3f, rough: f32) -> vec3f {
    var c = mix(vec3f(0.012, 0.008, 0.012), vec3f(0.050, 0.040, 0.080), smoothstep(-0.25, 0.6, r.y));
    if r.z < -0.03 {
        let h = p - r * p.z / r.z;
        let m = textureSampleLevel(mural, art, vec2f(h.x / 18.0 + 0.5, 1.0 - h.y / 6.75), 2.5 + rough * 7.0).rgb;
        let soft = 0.15 + 2.2 * rough;
        let bright = m * sqrt(m);
        c = mix(c, mix(bright, vec3f(dot(bright, vec3f(0.35, 0.5, 0.15))), 0.35) * 0.62, smoothstep(6.75 + soft, 6.75 - soft, h.y) * smoothstep(-soft * 0.3, soft, h.y) * smoothstep(9.0 + soft, 9.0 - soft, abs(h.x)));
    } else if r.z > 0.05 {
        let q = r.xy / r.z;
        let soft = 0.03 + 0.9 * rough;
        c += vec3f(1.05, 1.00, 1.15) * 1.5 * smoothstep(soft, -soft, sbox(q - vec2f(-0.50, 0.95), vec2f(0.42, 0.17), 0.0)) / (1.0 + 2.0 * rough);
        c += (g.tint.rgb + 0.12) * 1.3 * smoothstep(soft, -soft, sbox(q - vec2f(1.05, 0.62), vec2f(0.20, 0.34), 0.0)) / (1.0 + 2.0 * rough);
    }
    return c;
}
fn shine(p: vec3f, n: vec3f, v: vec3f, f0: vec3f, rough: f32, open: f32) -> vec3f {
    let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(n, v), 0.0), 5.0) * (1.0 - 0.8 * rough);
    return f * around(p, reflect(-v, n), rough) * (0.55 + 0.45 * open) * mix(0.18, 1.0, bounced.a);
}

const DECK = vec2f(2.52, 1.62);
// Ambient occlusion on the deck, from the things that stand on it.
fn crowded(q: vec2f) -> f32 {
    let d = q - DECK;
    return mix(0.30, 1.0, smoothstep(0.0, 0.060, length(d) - 0.444))
        * mix(0.42, 1.0, smoothstep(0.0, 0.040, length(d - vec2f(0.545, -0.225)) - 0.130))
        * mix(0.45, 1.0, smoothstep(0.0, 0.030, length(d - vec2f(-0.415, 0.250)) - 0.038))
        * mix(0.55, 1.0, smoothstep(0.0, 0.020, length(d - vec2f(0.392, 0.402)) - 0.020))
        * mix(0.55, 1.0, smoothstep(0.0, 0.020, length(d - vec2f(-0.390, -0.392)) - 0.051))
        * mix(0.60, 1.0, smoothstep(0.0, 0.022, sbox(d - vec2f(0.638, 0.262), vec2f(0.030, 0.024), 0.0)));
}

struct Point { p: vec3f, n: vec3f, v: vec3f, far: f32, open: f32, footprint: f32 }
fn point(in: Seen) -> Point {
    var n = normalize(in.normal);
    let to_eye = g.eye.xyz - in.world;
    let far = length(to_eye);
    let v = to_eye / far;
    if dot(n, v) < 0.0 { n = -n; }
    bounced = in.bounced;
    lamped = in.lamped;
    if in.skin == 1u || in.skin == 2u {
        // The first rows are the wall, the rest is the ground. Keep half a pixel from the border between them.
        let up = select(0.375 + clamp(in.world.z / 12.0, 0.0017, 0.9983) * 0.625, clamp(in.world.y / 6.75, 0.0027, 0.9973) * 0.375, in.skin == 1u);
        let uv = vec2f((in.world.x + 14.0) / 28.0, up);
        bounced = textureSampleLevel(bounced_map, art, uv, 0.0);
        lamped = textureSampleLevel(lamped_map, art, uv, 0.0);
    }
    // At night the bounced lamp light is replaced by a little blue from the sky.
    let sky = dot(bounced.rgb, vec3f(0.35, 0.45, 0.20));
    bounced = vec4f(mix(bounced.rgb, sky * vec3f(0.16, 0.22, 0.52), g.tint.w), bounced.a);
    return Point(in.world, n, v, far, shadow(in.world, n, in.position.xy), log2(max(length(fwidth(in.world)) / 0.0044, 1.0)));
}

// Haze around the lamps.
fn finish(at_: Point, color: vec3f) -> vec4f {
    var c = color;
    let v = at_.v;
    let far = at_.far;
    for (var i = 0; i < 3; i++) {
        let at = vec3f(g.lamps[i], 5.35, 1.04);
        let t = clamp(dot(at - g.eye.xyz, -v), 0.0, far);
        let near = g.eye.xyz - v * t;
        let d = length((near - at) * vec3f(1.0, 0.55, 1.0));
        c += (1.0 - 0.9 * g.tint.w) * (WARM * 0.060 * smoothstep(3.4, 0.0, d) * step(near.y, 5.9) + WARM * 0.10 * exp(-d * 5.0));
    }
    return vec4f(c, 1.0);
}

@fragment
fn fs_wall(in: Seen) -> @location(0) vec4f {
    let s = point(in);
    var n = s.n;
    let p = s.p;
    let v = s.v;
    let open = s.open;
    let footprint = s.footprint;
    var c = vec3f(0.0);
    let blur = max(footprint, 0.0) + g.how.y * 4.2;
    let w = wall(p.xy, blur);
    let e = 0.004;
    let fade = clamp(1.4 - 0.5 * footprint - g.how.y, 0.0, 1.0);
    let here = brick(p.xy);
    let bump = vec2f(relief(here) - relief(brick(p.xy + vec2f(e, 0.0))), relief(here) - relief(brick(p.xy + vec2f(0.0, e)))) / e;
    n = normalize(vec3f(clamp(bump, vec2f(-1.6), vec2f(1.6)) * fade + w.slope * (0.4 + 0.6 * fade), 1.0));
    // Fresh paint is a little shinier than bare clay.
    c = lit(p, n, v, w.color, 0.0, mix(0.46, 0.80, w.bare), open);
    return finish(s, c);
}

@fragment
fn fs_ground(in: Seen) -> @location(0) vec4f {
    let s = point(in);
    var n = s.n;
    let p = s.p;
    let v = s.v;
    let open = s.open;
    var c = vec3f(0.0);
    // Asphalt with puddles in its hollows.
    let q = p.xz;
    let hollow = clouds(q * vec2f(0.85, 1.25) + 2.0);
    let wet = smoothstep(0.47, 0.54, hollow + 0.12 * smoothstep(2.0, 0.2, p.z));
    let grit = vary(q * 85.0);
    let stone = vec3f(0.060, 0.054, 0.066) * (0.55 + 0.75 * grit) * (0.7 + 0.6 * clouds(q * 3.0));
    let ripple = (vec2f(vary(q * 5.0 + g.eye.w * 0.35), vary(q * 5.0 - g.eye.w * 0.30 + 40.0)) - 0.5) * 0.020;
    let rough = (vec2f(grit, vary(q * 85.0 + 31.0)) - 0.5) * 0.30;
    n = normalize(vec3f(mix(rough, ripple, wet), 1.0).xzy);
    c = lit(p, n, v, mix(stone, stone * 0.35, wet), 0.0, mix(0.55, 0.20, wet), open);
    let fresnel = 0.04 + 0.96 * pow(1.0 - max(dot(v, n), 0.0), 5.0);
    let seen = mirrored(p, reflect(-v, n), mix(4.0, 0.6, wet) + g.how.y * 2.0);
    c += seen * mix(fresnel * 0.55 + 0.05, fresnel * 0.9 + 0.30, wet);
    return finish(s, c);
}

@fragment
fn fs_record(in: Seen) -> @location(0) vec4f {
    let s = point(in);
    let n = s.n;
    let p = s.p;
    let v = s.v;
    let open = s.open;
    let footprint = s.footprint;
    var c = vec3f(0.0);
    // Grooves reflect along their length, so each light becomes two fans.
    let r = in.uv.y / 0.40;
    let from_center = normalize(vec3f(in.own.x - 2.52, 0.0, in.own.z - 1.62) + 1e-5);
    let out_ = normalize((g.platter * vec4f(from_center, 0.0)).xyz);
    let along = cross(vec3f(0.0, 1.0, 0.0), out_);
    c = vec3f(0.006, 0.006, 0.007);
    let ridge = 0.45 + 0.9 * vary(vec2f(r * 230.0, 1.0)) * clamp(2.0 - footprint * 0.7, 0.2, 1.0) + 0.35 * vary(vec2f(r * 38.0, 7.0));
    let gap = smoothstep(0.004, 0.0, min(abs(r - 0.56), min(abs(r - 0.70), abs(r - 0.83)))) + smoothstep(0.42, 0.40, r) + smoothstep(0.955, 0.965, r);
    var lights = array<vec4f, 5>(vec4f(normalize(SUN), 0.42 * open), lamp(1, p) * vec4f(1.0, 1.0, 1.0, lamped.y), lamp(2, p) * vec4f(1.0, 1.0, 1.0, lamped.z), vec4f(normalize(vec3f(-7.0, 5.5, 9.0) - p), 0.75), vec4f(normalize(vec3f(7.0, 5.5, 9.0) - p), 0.65));
    var hues = array<vec3f, 5>(vec3f(0.86, 0.80, 1.0), WARM, WARM, g.tint.rgb, other_hue());
    for (var i = 0; i < 5; i++) {
        let h = normalize(lights[i].xyz + v);
        let slip = dot(h, along);
        let on = max(1.0 - slip * slip, 0.0);
        // Two widths: the walls of the grooves, and their polished edges.
        let fan = 0.35 * pow(on, 70.0) + pow(on, 620.0);
        c += hues[i] * lights[i].w * (fan * ridge * ridge * (1.0 - 0.85 * min(gap, 1.0)) * 0.30 + pow(on, 2600.0) * gap * 0.30);
    }
    // Reflections in the vinyl, and dust on it.
    c += shine(p, n, v, vec3f(0.045), mix(0.24, 0.05, min(gap, 1.0)), open) * 0.9;
    let speck = in.own.xz * 330.0;
    c += vec3f(0.16, 0.14, 0.15) * open * step(0.988, ihash(floor(speck))) * smoothstep(0.42, 0.10, length(fract(speck) - 0.5)) * clamp(1.4 - footprint * 2.0, 0.0, 1.0);
    // The label turns with the record.
    let m = (in.own.xz - vec2f(2.52, 1.62)) / 0.140;
    let l = length(m);
    if l < 1.0 {
        let aa = max(fwidth(l), 0.004);
        var paper = vec4f(g.label.rgb, 1.0);
        paper = tone(paper, 0.18 - m.y, INK, 0.90, aa);
        paper = tone(paper, abs(l - 0.90) - 0.018, CREAM, 0.9, aa);
        paper = tone(paper, sstar(m - vec2f(0.0, -0.42), 0.30, 5.0, 0.45), CREAM, 1.0, aa);
        // Small print, as rows of words.
        for (var i = 0; i < 4; i++) {
            let row = 0.36 + 0.115 * f32(i);
            let word = step(0.30, vary(vec2f(m.x * select(26.0, 15.0, i == 0), 3.0 * f32(i) + 1.0)));
            let size = vec2f(array<f32, 4>(0.46, 0.34, 0.40, 0.22)[i], select(0.020, 0.036, i == 0));
            paper = tone(paper, sbox(m - vec2f(0.0, row), size, 0.0) + 9.0 * (1.0 - word) * step(aa, 0.05), CREAM, select(0.65, 1.0, i == 0), aa);
        }
        let old = 0.86 + 0.22 * clouds(m * 5.0);
        // A pressed ring in the paper, and wear around the hole.
        let ring = smoothstep(0.022, 0.0, abs(l - 0.52));
        let hole = smoothstep(0.075, 0.095, l);
        let printed = lit(p, normalize(n + vec3f(m.x, 0.0, m.y) * ring * 0.22 * sign(l - 0.52)), v, paper.rgb * old * (0.45 + 0.55 * hole) * 0.85, 0.0, 0.62, open);
        c = mix(c, printed, smoothstep(1.0, 1.0 - aa, l));
    }
    return finish(s, c);
}

// What a skin sets. All of them share one call of `lit` and `shine`: each more would take a second to compile.
struct Skin { n: vec3f, base: vec3f, metal: f32, rough: f32, gloss: vec3f, gloss_rough: f32, times: f32, plus: vec3f }

@fragment
fn fs_other(in: Seen) -> @location(0) vec4f {
    let s = point(in);
    let n = s.n;
    let p = s.p;
    let v = s.v;
    let open = s.open;
    var gloss = 1.0;
    // No gloss unless a skin sets its roughness.
    var k = Skin(n, in.color, 0.0, 0.42, vec3f(0.0), 0.0, 1.0, vec3f(0.0));
    switch in.skin {
        case 4u: {
            let base = in.color * (0.9 + 0.15 * vary(in.own.xy * 60.0));
            k = Skin(n, base, 0.88, 0.34, base * 0.7, 0.34, 1.0, vec3f(0.0));
        }
        case 5u: {
            // Scuffed black paint, worn to the wood in spots.
            let q = in.own.xy * 26.0 + in.own.z * 19.0;
            let worn = smoothstep(0.72, 0.84, clouds(q * 0.35) + 0.10 * vary(q * 3.0));
            k.base = mix(in.color * (0.75 + 0.5 * vary(q * 4.0)), vec3f(0.16, 0.12, 0.10), worn * 0.6);
            k.rough = 0.52;
        }
        case 6u: { return finish(s, in.color * mix(1.0, 0.03, g.tint.w)); }
        case 7u: {
            // Four rows of dots. The strobe holds them almost still; they drift slowly, as with the pitch slightly off.
            let to_middle = p.xz - DECK;
            let turn = atan2(to_middle.y, to_middle.x) / 6.2831853 + 0.0011 * g.eye.w;
            let y = clamp((in.own.y - 1.022) / 0.032, 0.0, 1.0) * 4.0;
            let row = min(floor(y), 3.0);
            let count = 176.0 + row * 7.0;
            let cell = vec2f((fract(turn * count + 0.31 * row) - 0.5) * 2.75 / count, (y - row - 0.5) * 0.0083);
            let aa = max(fwidth(p.y) * 1.2, 0.0005);
            let d = length(cell) - 0.0029;
            let raised = smoothstep(aa, -aa, d);
            let across = normalize(cross(n, vec3f(0.0, 1.0, 0.0)));
            let bulge = normalize(n + (across * cell.x + vec3f(0.0, 1.0, 0.0) * cell.y) * raised * 150.0);
            let near = smoothstep(0.30, 0.03, distance(p, vec3f(2.145, 1.05, 1.85)));
            let base = mix(in.color, vec3f(0.80, 0.79, 0.81), raised * (0.70 + 0.30 * near));
            let rough = mix(0.50, 0.20, raised);
            k = Skin(bulge, base, 0.85, rough, base, rough, 1.0, vec3f(1.0, 0.07, 0.02) * (0.10 + 1.5 * raised) * near * near);
        }
        case 8u: { k.rough = 0.48; }
        case 9u: {
            let y = (in.own.y - 0.014) / 0.158;
            let band = smoothstep(0.02, 0.0, abs(y - 0.55) - 0.16);
            let word = step(0.45, vary(vec2f(in.uv.x * 40.0, 1.0))) * smoothstep(0.02, 0.0, abs(y - 0.55) - 0.06);
            k.base = mix(mix(in.color, CREAM, band), INK, word * band);
            k.metal = 0.15;
            k.rough = 0.32;
        }
        case 10u, 13u: {
            // Fine metallic grain in the paint, dulled in spots.
            let grain = clamp(1.6 - length(fwidth(p)) * 700.0, 0.0, 1.0);
            let q = in.own.xz * 620.0 + in.own.y * 410.0;
            let fleck = (vec2f(vary(q), vary(q + 37.0)) - 0.5) * 0.045 * grain;
            let m = normalize(n + vec3f(fleck.x, 0.0, fleck.y));
            let hands = clouds(in.own.xz * 9.0 + 3.0);
            var base = in.color * (0.93 + 0.12 * hands);
            // Nicks along the front edge.
            let nick = smoothstep(0.80, 0.86, vary(in.own.xy * vec2f(95.0, 260.0))) * step(0.6, n.z) * smoothstep(1.000, 1.010, in.own.y) * step(2.04, in.own.z);
            base = mix(base, vec3f(0.10), nick * 0.7);
            var ink = 0.0;
            if in.skin == 13u && n.y > 0.8 {
                // One long mark at zero, short ones for each step, and longer ones every fourth.
                let z = (in.uv.x - 0.5) * 16.0 / 0.86;
                let x = abs(in.uv.y - 0.5) * 0.112;
                let step_ = abs(fract(z + 0.5) - 0.5) / 16.0 * 0.86 * 0.40;
                let whole = round(z);
                let long = select(select(0.030, 0.036, whole % 4.0 == 0.0), 0.042, whole == 0.0);
                let aa = max(length(fwidth(p.xz)), 0.0003);
                ink = smoothstep(aa, -aa, step_ - 0.0007) * smoothstep(aa, -aa, abs(x - (0.016 + long) * 0.5) - (long - 0.016) * 0.5) * step(abs(whole), 8.0);
                base = mix(base, vec3f(0.012), ink);
            }
            let shut = select(1.0, crowded(p.xz), n.y > 0.7 && in.own.y > 1.005 && in.own.y < 1.016);
            let rough = 0.36 + 0.14 * hands + 0.2 * ink;
            // The strobe lamp spills over the paint.
            let spill = base * vec3f(1.6, 0.10, 0.03) * smoothstep(0.13, 0.0, distance(p, vec3f(2.15, 1.03, 1.85))) * max(dot(n, normalize(vec3f(2.14, 1.05, 1.85) - p)), 0.0);
            k = Skin(m, base, 0.72, rough, base * 0.75, rough, shut, spill);
        }
        case 11u: {
            // Lathe marks: faint rings that stretch the highlight.
            let line = vary(vec2f(in.uv.y * 2600.0, 3.0)) - 0.5;
            let m = normalize(n + vec3f(0.0, 0.05 * line, 0.0));
            gloss = 1.35;
            k = Skin(m, in.color, 1.0, 0.20, in.color, 0.13, 1.0, vec3f(0.0));
        }
        case 12u: {
            let turn = in.uv.x * 110.0;
            let fine = clamp(1.5 - fwidth(turn) * 1.6, 0.0, 1.0);
            let ridge = mix(0.55, abs(fract(turn) - 0.5) * 2.0, fine);
            k = Skin(n, in.color, 0.95, 0.30, in.color, 0.30, 0.22 + 1.15 * ridge * ridge, vec3f(0.0));
        }
        case 14u: {
            k.n = normalize(n + (vary(in.own.xz * 700.0) - 0.5) * 0.10);
            k.base = in.color * (0.92 + 0.16 * vary(in.own.xz * 240.0 + in.own.y * 300.0));
            k.rough = 0.58;
        }
        default: {}
    }
    var c = lit(p, k.n, v, k.base, k.metal, k.rough, open);
    if k.gloss_rough > 0.0 { c += shine(p, k.n, v, k.gloss, k.gloss_rough, open) * gloss; }
    return finish(s, c * k.times + k.plus);
}

struct Full { @builtin(position) position: vec4f, @location(0) uv: vec2f }
@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var linear_clamp: sampler;

@group(1) @binding(2) var history: texture_2d<f32>;
@group(1) @binding(3) var deep: texture_depth_multisampled_2d;

// Tone maps before averaging, so that single bright pixels do not dominate.
fn tame(c: vec3f) -> vec3f { return c / (1.0 + max(c.r, max(c.g, c.b))); }
fn untame(c: vec3f) -> vec3f { return c / max(1.0 - max(c.r, max(c.g, c.b)), 0.004); }

// TAA: blends this frame with the history.
@fragment
fn settle(in: Full) -> @location(0) vec4f {
    let at = vec2i(in.position.xy);
    let size = vec2i(g.past.yz);
    let now = tame(max(textureLoad(picture, at, 0).rgb, vec3f(0.0)));
    if g.past.x < 0.5 { return vec4f(untame(now), 1.0); }
    // Neighbourhood statistics, and the nearest depth, so that edges move with what is in front.
    var mean = vec3f(0.0);
    var spread = vec3f(0.0);
    var near = 1.0;
    var from_ = at;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(at + vec2i(x, y), vec2i(0), size - 1);
            let c = tame(max(textureLoad(picture, q, 0).rgb, vec3f(0.0)));
            mean += c;
            spread += c * c;
            let d = textureLoad(deep, q, 0);
            if d < near { near = d; from_ = q; }
        }
    }
    mean /= 9.0;
    let sigma = sqrt(max(spread / 9.0 - mean * mean, vec3f(0.0)));
    let uv = (vec2f(from_) + 0.5) / g.past.yz;
    let world = g.back * vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), near, 1.0);
    let old = g.before * vec4f(world.xyz / world.w, 1.0);
    let old_uv = old.xy / old.w * vec2f(0.5, -0.5) + 0.5 + (vec2f(at) - vec2f(from_)) / g.past.yz;
    if any(old_uv < vec2f(0.0)) || any(old_uv > vec2f(1.0)) || old.w <= 0.0 { return vec4f(untame(now), 1.0); }
    // Catmull-Rom filter with five samples. Bilinear filtering would blur the history a little more each frame.
    let p = old_uv * g.past.yz;
    let c1 = floor(p - 0.5) + 0.5;
    let f = p - c1;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w2 = 1.0 - w0 - w1 - w3;
    let w12 = w1 + w2;
    let t0 = (c1 - 1.0) / g.past.yz;
    let t3 = (c1 + 2.0) / g.past.yz;
    let t12 = (c1 + w2 / w12) / g.past.yz;
    var sum = vec4f(textureSampleLevel(history, linear_clamp, t12, 0.0).rgb, 1.0) * w12.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(t12.x, t0.y), 0.0).rgb, 1.0) * w12.x * w0.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(t0.x, t12.y), 0.0).rgb, 1.0) * w0.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(t3.x, t12.y), 0.0).rgb, 1.0) * w3.x * w12.y;
    sum += vec4f(textureSampleLevel(history, linear_clamp, vec2f(t12.x, t3.y), 0.0).rgb, 1.0) * w12.x * w3.y;
    let before = tame(max(sum.rgb / sum.w, vec3f(0.0)));
    let kept = clamp(before, mean - 1.35 * sigma, mean + 1.35 * sigma);
    return vec4f(untame(mix(kept, now, 0.10)), 1.0);
}

fn film(x: vec3f) -> vec3f {
    // ACES curve.
    let y = max(x, vec3f(0.0)) * 1.05;
    return (y * (2.51 * y + 0.03)) / (y * (2.43 * y + 0.59) + 0.14);
}

@fragment
fn develop(in: Full) -> @location(0) vec4f {
    let q = in.uv - 0.5;
    let r2 = dot(q, q);
    // Chromatic aberration toward the edge.
    let s = q * r2 * 0.010;
    // Motion blur along the way each pixel moved while the shutter was open.
    var way = vec2f(0.0);
    if g.past.x > 0.5 {
        let world = g.back * vec4f(in.uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), textureLoad(deep, vec2i(in.position.xy), 0), 1.0);
        let old = g.before * vec4f(world.xyz / world.w, 1.0);
        way = (in.uv - (old.xy / old.w * vec2f(0.5, -0.5) + 0.5)) * g.past.w;
        way *= min(1.0, 0.045 / max(length(way), 1e-6));
    }
    var c = vec3f(0.0);
    let jitter = fract(52.9829189 * fract(dot(in.position.xy + 5.588238 * g.lamps.w, vec2f(0.06711056, 0.00583715))));
    // One sample is enough without motion.
    let looks = select(12, 1, length(way * g.past.yz) < 0.7);
    for (var i = 0; i < looks; i++) {
        let at = in.uv + way * ((f32(i) + jitter) / f32(looks) - 0.5) * select(1.0, 0.0, looks == 1);
        c += vec3f(textureSampleLevel(picture, linear_clamp, at - s, 0.0).r, textureSampleLevel(picture, linear_clamp, at, 0.0).g, textureSampleLevel(picture, linear_clamp, at + s, 0.0).b);
    }
    c /= f32(looks);
    // At night colors shift toward blue and the middle, behind the record, is darkened, so that the lanes stand out.
    let grey = dot(c, vec3f(0.25, 0.60, 0.15));
    c = mix(c, mix(vec3f(grey) * vec3f(0.62, 0.74, 1.25), c, 0.52), g.tint.w);
    let behind = length((in.uv - vec2f(0.46, 0.62)) * vec2f(1.25, 0.95));
    c *= mix(1.0, 0.30 + 0.70 * smoothstep(0.10, 0.62, behind), g.tint.w);
    let grain = ihash(floor(in.position.xy) + floor(g.eye.w * 24.0) * 17.0) - 0.5;
    let vignette = 1.0 - smoothstep(0.10, 0.62, r2) * 0.75;
    let out_ = pow(film(c * vignette * 1.25), vec3f(1.0 / 1.85));
    // Lamps and polished edges go above 1, so that they bloom.
    let glow = min(max(c * vignette - 0.75, vec3f(0.0)) * 0.55, vec3f(3.5));
    return vec4f((max(out_ + grain * 0.030 * (1.0 - out_), vec3f(0.0)) + glow) * g.how.x, 1.0);
}
