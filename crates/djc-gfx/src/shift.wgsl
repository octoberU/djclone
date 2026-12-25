// The changes from one screen to the next. The first style sorts the pixels of every column of the old screen by
// brightness until they have run together, then sorts them back into the new screen.

struct Shift {
    // Progress from 0 to 1, and 1 to sort bright pixels down or 0 for up.
    t: f32,
    falls: f32,
    columns: u32,
    rows: u32,
    // The rows rounded up to a power of two, for the bitonic sort.
    slots: u32,
    // Size of a sorted cell in pixels. Pixels keep their place inside the cell.
    cell: u32,
    style: u32,
    // Different for every change.
    number: u32,
}

@group(0) @binding(0) var old: texture_2d<f32>;
@group(0) @binding(1) var fresh: texture_2d<f32>;
@group(0) @binding(2) var<uniform> shift: Shift;
// For each place in a column: the row its pixels come from.
@group(0) @binding(3) var<storage, read_write> placed: array<u32>;
@group(0) @binding(4) var<storage, read> source: array<u32>;
// Mirrors the screens at their edges.
@group(0) @binding(5) var smooth_mirror: sampler;

const MOST: u32 = 2048u;
const WORKERS: u32 = 256u;
// For loops that all invocations leave at the same time. DirectX allows barriers only after those.
const SHARES: u32 = MOST / WORKERS;

fn hash(x: f32) -> f32 {
    return fract(sin(x * 12.9898) * 43758.547);
}

fn wave(x: f32) -> f32 {
    let i = floor(x);
    let f = fract(x);
    return mix(hash(i), hash(i + 1.0), f * f * (3.0 - 2.0 * f));
}

// How sorted a column is, and whether it shows the new screen. Each column has its own delay.
fn stage(column: u32) -> vec2f {
    let x = f32(column) / f32(shift.columns);
    let late = 0.62 * wave(x * 9.0 + 3.0) + 0.26 * wave(x * 41.0) + 0.12 * hash(f32(column));
    let own = clamp(shift.t * 1.45 - late * 0.45, 0.0, 1.0);
    return vec2f(1.0 - abs(2.0 * own - 1.0), step(0.5, own));
}

var<workgroup> keys: array<u32, MOST>;

@compute @workgroup_size(256)
fn sort(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) worker: u32) {
    let column = group.x;
    let now = stage(column);
    // Pixels brighter than this join a run with their neighbours. At the peak even black does.
    let least = i32(1000.0 * (0.80 - 1.05 * pow(now.x, 0.75)));
    for (var share = 0u; share < SHARES; share++) {
        let i = worker + share * WORKERS;
        var key = 0xffffffffu;
        if i < shift.rows {
            let at = vec2i(vec2u(column, i) * shift.cell + shift.cell / 2u);
            var c = vec3f(0.0);
            if now.y > 0.5 { c = textureLoad(fresh, at, 0).rgb; } else { c = textureLoad(old, at, 0).rgb; }
            key = u32(1023.0 * sqrt(clamp(dot(c, vec3f(0.30, 0.55, 0.15)), 0.0, 1.0)));
        }
        keys[i] = key;
    }
    workgroupBarrier();
    // Number the runs. A pixel in none is a run of its own, so it stays in place.
    if worker == 0u {
        var run = 0u;
        var before = false;
        for (var i = 0u; i < shift.rows; i++) {
            let light = keys[i];
            let loose = i32(light) > least;
            if i > 0u && !(loose && before) { run += 1u; }
            before = loose;
            let order = select(1023u - light, light, shift.falls > 0.5);
            keys[i] = (run << 21u) | (order << 11u) | i;
        }
    }
    workgroupBarrier();
    for (var k = 2u; k <= shift.slots; k <<= 1u) {
        for (var j = k >> 1u; j > 0u; j >>= 1u) {
            for (var share = 0u; share < SHARES / 2u; share++) {
                let i = worker + share * WORKERS;
                if i >= shift.slots / 2u { continue; }
                let a = ((i & ~(j - 1u)) << 1u) | (i & (j - 1u));
                let b = a + j;
                let x = keys[a];
                let y = keys[b];
                if (x > y) == ((a & k) == 0u) {
                    keys[a] = y;
                    keys[b] = x;
                }
            }
            workgroupBarrier();
        }
    }
    for (var share = 0u; share < SHARES; share++) {
        let i = worker + share * WORKERS;
        if i < shift.rows { placed[column * shift.rows + i] = keys[i] & 2047u; }
    }
}

fn sorted(pixel: vec2u) -> vec3f {
    let cell = min(pixel / shift.cell, vec2u(shift.columns, shift.rows) - 1u);
    let now = stage(cell.x);
    let came = source[cell.x * shift.rows + cell.y];
    let at = vec2i(i32(pixel.x), i32(pixel.y) + (i32(came) - i32(cell.y)) * i32(shift.cell));
    var c = vec3f(0.0);
    if now.y > 0.5 { c = textureLoad(fresh, at, 0).rgb; } else { c = textureLoad(old, at, 0).rgb; }
    // Pixels that have moved are a little brighter.
    let moved = select(0.0, 1.0, came != cell.y);
    return c * (1.0 + 0.35 * moved * now.x);
}

fn some(salt: f32) -> f32 { return hash(f32(shift.number) * 1.37 + salt * 3.11 + 0.5); }

// Integer hash, which is exactly the same for every pixel.
fn knot(p: vec2f) -> f32 {
    var x = bitcast<u32>(i32(p.x)) * 1597334677u ^ bitcast<u32>(i32(p.y)) * 3812015801u;
    x = (x ^ (x >> 15u)) * 2246822519u;
    return f32((x ^ (x >> 13u)) & 65535u) / 65535.0;
}

fn field(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let h = vec4f(knot(i), knot(i + vec2f(1.0, 0.0)), knot(i + vec2f(0.0, 1.0)), knot(i + 1.0));
    return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y);
}

fn turned(p: vec2f, a: f32) -> vec2f { return vec2f(p.x * cos(a) - p.y * sin(a), p.x * sin(a) + p.y * cos(a)); }

fn color(i: f32) -> vec3f {
    let all = array<vec3f, 5>(vec3f(0.80, 0.09, 0.60), vec3f(0.96, 0.42, 0.05), vec3f(0.94, 0.89, 0.13), vec3f(0.06, 0.52, 0.50), vec3f(0.80, 0.13, 0.07));
    return all[u32(i) % 5u];
}

// The old and the new screen at a place relative to the middle, in screen heights.
fn was(q: vec2f) -> vec3f {
    let size = vec2f(textureDimensions(old));
    let p = q * size.y + size * 0.5 - 0.5;
    let i = floor(p);
    let f = p - i;
    let last = vec2i(size) - 1;
    let a = vec2i(i);
    let up = mix(textureLoad(old, clamp(a, vec2i(0), last), 0).rgb, textureLoad(old, clamp(a + vec2i(1, 0), vec2i(0), last), 0).rgb, f.x);
    let down = mix(textureLoad(old, clamp(a + vec2i(0, 1), vec2i(0), last), 0).rgb, textureLoad(old, clamp(a + vec2i(1, 1), vec2i(0), last), 0).rgb, f.x);
    return mix(up, down, f.y);
}
fn next(q: vec2f) -> vec3f {
    let size = vec2f(textureDimensions(fresh));
    return textureLoad(fresh, clamp(vec2i(floor(q * size.y + size * 0.5)), vec2i(0), vec2i(size) - 1), 0).rgb;
}

// Rollers on separate tracks with separate delays, with two coats of paint before the new picture.
fn roll(q: vec2f, wide: f32) -> vec3f {
    let lean = (some(1.0) - 0.5) * 0.50;
    let r = turned(q, lean);
    let tracks = 4.0 + floor(some(2.0) * 2.0);
    let v = (r.y / (1.0 + 2.0 * abs(sin(lean)) * wide) + 0.5) * tracks + 0.05 * (wave(r.x * 7.0 + 3.0) - 0.5);
    let track = clamp(floor(v), 0.0, tracks - 1.0);
    let late = 0.30 * hash(track * 5.1 + f32(shift.number));
    let p = clamp((shift.t - late) / 0.70, 0.0, 1.0);
    let way = select(-1.0, 1.0, (track + shift.falls) % 2.0 > 0.5);
    let x = r.x * way;
    let reach = wide * 0.5 + 0.30;
    // Ease out.
    let front = mix(-reach, reach + 1.75, p * (1.45 - 0.45 * p));
    let bristle = (wave(v * 30.0 + track * 9.0) - 0.5) * 0.17 + (wave(v * 131.0) - 0.5) * 0.07;
    let bristle2 = (wave(v * 41.0 + 77.0) - 0.5) * 0.24 + (wave(v * 160.0 + 5.0) - 0.5) * 0.09;
    let d = x - front - bristle;
    let first = color(floor(some(3.0) * 5.0));
    let second = color(floor(some(3.0) * 5.0) + 1.0 + floor(some(4.0) * 3.0));
    let grain = 0.80 + 0.34 * wave(v * 90.0 + 11.0) * (0.6 + 0.4 * wave(x * 9.0 + v * 3.0));
    if d > 0.0 { return was(q) * mix(0.45, 1.0, smoothstep(0.0, 0.07, d)); }
    if d > -0.62 + bristle2 { return first * grain * (1.0 + 0.7 * smoothstep(-0.025, 0.0, d)); }
    if d > -1.25 + bristle { return second * grain * mix(0.62, 1.0, smoothstep(-0.62, -0.70, d - bristle2)); }
    return next(q) * mix(0.55, 1.0, smoothstep(-1.25, -1.34, d - bristle));
}

// Horizontal position of the rip, by height.
fn rip(y: f32) -> f32 {
    return (some(6.0) - 0.5) * 0.7 + (some(7.0) - 0.5) * 0.9 * y + 0.10 * (wave(y * 7.0 + 30.0) - 0.5) + 0.035 * (wave(y * 31.0) - 0.5) + 0.012 * (wave(y * 120.0) - 0.5);
}

fn tear(q: vec2f, wide: f32) -> vec3f {
    var c = next(q);
    let k = shift.t;
    let pull = k * k * (0.35 + 0.65 * k);
    var shade = 1.0;
    for (var i = 0; i < 2; i++) {
        let side = f32(i) * 2.0 - 1.0;
        // Pivots on its lower corner while it rips, then falls.
        let hold = vec2f(side * wide * 0.5, 0.62);
        let turn = side * (0.055 * smoothstep(0.0, 0.25, k) + 1.25 * pull);
        let fall = vec2f(side * 0.55 * pull, 1.05 * pull * pull);
        let p = turned(q - hold - fall, -turn) + hold;
        let d = (p.x - rip(p.y)) * side;
        let inside = min(d, min(wide * 0.5 - abs(p.x), 0.5 - abs(p.y)));
        if inside > 0.0 {
            // The white core of torn paper.
            let core = 0.010 + 0.022 * wave(p.y * 23.0 + 9.0 * f32(i));
            let sheet = was(p) * mix(1.0, 0.72 + 0.4 * smoothstep(0.0, 0.5, d), smoothstep(0.0, 0.1, k));
            let paper = vec3f(0.90, 0.86, 0.78) * (0.84 + 0.22 * field(p * 190.0));
            return mix(paper, sheet, smoothstep(core, core + 0.003, d)) * shade;
        }
        shade *= mix(0.45, 1.0, smoothstep(0.0, 0.10, -inside + 0.02));
    }
    return c * shade;
}

// Rings of the picture turn at different speeds and come back as the new screen.
fn spin(q: vec2f, wide: f32) -> vec3f {
    let far = length(q);
    let ring = floor(far * 13.0);
    let own = clamp(shift.t * 1.75 - 0.75 * far / length(vec2f(wide, 1.0) * 0.5) - 0.06 * hash(ring + 3.0), 0.0, 1.0);
    let speed = (0.6 + 1.5 * hash(ring * 3.7 + f32(shift.number))) * select(-1.0, 1.0, hash(ring * 9.1) > 0.35);
    let away = 1.0 - abs(2.0 * own - 1.0);
    var c = vec3f(0.0);
    if own < 0.5 { c = was(turned(q, speed * own * own * 5.0)); } else { c = next(turned(q, -speed * (1.0 - own) * (1.0 - own) * 5.0)); }
    // Black vinyl in between, with two fans of light on it.
    let a = atan2(q.y, q.x) + shift.t * 5.0;
    let fan = pow(abs(cos(a)), 60.0) + 0.6 * pow(abs(cos(a + 1.1)), 90.0);
    let groove = 0.55 + 0.45 * wave(far * 420.0);
    let vinyl = vec3f(0.020, 0.018, 0.022) + vec3f(1.0, 0.86, 0.72) * fan * groove * 0.55;
    let edge = smoothstep(0.0, 0.010, min(fract(far * 13.0), 1.0 - fract(far * 13.0)) / 13.0);
    c = mix(c, vinyl, smoothstep(0.35, 0.92, away));
    return c * mix(1.0, 0.35 + 0.65 * edge, smoothstep(0.02, 0.3, away));
}

// Printed record sleeves between the two screens.
fn sleeve(p: vec2f, wide: f32, n: f32) -> vec3f {
    let ink = color(n * 2.0 + floor(some(4.0) * 5.0));
    let other = color(n * 2.0 + 1.0 + floor(some(4.0) * 5.0));
    let paper = vec3f(0.93, 0.89, 0.80);
    var c = ink;
    let r = turned(p, 0.5 * (some(n + 20.0) - 0.5));
    if n < 1.5 {
        let d = length(p - vec2f(0.16 * wide, -0.05));
        c = mix(c, other, step(d, 0.36));
        c = mix(c, paper, step(d, 0.25) * step(0.5, fract(d * 22.0)));
        c = mix(c, vec3f(0.05), step(d, 0.045));
    } else {
        c = mix(c, other, step(0.5, fract(r.x * 2.6 + 0.2)));
        c = mix(c, paper, step(0.86, fract(r.x * 2.6 + 0.2)));
    }
    c = mix(c, paper, step(abs(p.y - 0.36), 0.045) * step(abs(p.x + 0.22 * wide), 0.20 * wide));
    // The ring that the record wears into the cardboard.
    let worn = smoothstep(0.012, 0.0, abs(length(p) - 0.44)) * field(p * 24.0);
    return c * (0.86 + 0.20 * field(p * 160.0)) + 0.22 * worn;
}

// A sheet standing on the lower edge of the screen and tipping towards the viewer: the place on it, its height from 0
// to 1, and whether it is there.
fn tipped(q: vec2f, turn: f32, wide: f32) -> vec4f {
    let eye = 1.5;
    let down = cos(turn) - q.y * sin(turn) / eye;
    let h = (0.5 - q.y) / max(down, 0.0001);
    let depth = eye - h * sin(turn);
    let p = vec2f(q.x * depth / eye, 0.5 - h);
    let there = down > 0.0 && depth > 0.05 && h >= 0.0 && h <= 1.0 && abs(p.x) < wide * 0.5;
    return vec4f(p, h, select(0.0, 1.0, there));
}

fn dig(q: vec2f, wide: f32) -> vec3f {
    let forward = shift.falls > 0.5;
    let time = select(1.0 - shift.t, shift.t, forward);
    // The last sheet waits a little further back.
    let near = clamp((time - 0.40) / 0.50, 0.0, 1.0);
    let at = vec2f(q.x, q.y - 0.5) * (1.0 + 0.10 * (1.0 - near * near * (3.0 - 2.0 * near))) + vec2f(0.0, 0.5);
    var c = vec3f(0.02);
    if abs(at.x) < wide * 0.5 && abs(at.y) < 0.5 { if forward { c = next(at); } else { c = was(at); } }
    // From the back to the front.
    for (var i = 2; i >= 0; i--) {
        let n = f32(i);
        let k = clamp((time - 0.17 * n) / 0.56, 0.0, 1.0);
        let turn = 1.72 * k * k * (0.35 + 0.65 * k);
        c *= mix(0.40, 1.0, smoothstep(0.1, 1.25, turn));
        let on = tipped(q, turn, wide);
        var sheet = vec3f(0.0);
        if i > 0 { sheet = sleeve(on.xy, wide, n); } else if forward { sheet = was(on.xy); } else { sheet = next(on.xy); }
        // Light from above slides off as it tips.
        let glint = (turn - 0.30 - 0.25 * on.z) * 6.0;
        let light = mix(1.0, 0.45, smoothstep(0.0, 1.2, turn)) + 0.55 * exp(-glint * glint) * on.z * smoothstep(0.0, 0.05, turn);
        // The upper edge of the cardboard.
        let rim = smoothstep(0.988, 0.994, on.z) * smoothstep(0.0, 0.05, turn);
        c = mix(c, mix(sheet, vec3f(0.80, 0.76, 0.68), rim) * light, on.w);
    }
    return c;
}

// How a screen is graded, from the first step to the last.
struct Look {
    // The darkest and the brightest value that are kept.
    low: f32,
    high: f32,
    // Silver left in the film: hard contrast, little color.
    bleach: f32,
    // Mapped to purple by brightness.
    purple: f32,
    // Exposure in stops.
    stops: f32,
}

var<private> before: Look;
var<private> after: Look;
// How far away the old and the new screen are, 1 is normal.
var<private> lens: vec2f = vec2f(1.0, 1.0);

fn luma(c: vec3f) -> f32 { return dot(c, vec3f(0.30, 0.59, 0.11)); }

fn purples(y: f32) -> vec3f {
    var c = mix(vec3f(0.030, 0.008, 0.075), vec3f(0.27, 0.035, 0.52), smoothstep(0.0, 0.22, y));
    c = mix(c, vec3f(0.66, 0.09, 0.68), smoothstep(0.18, 0.52, y));
    c = mix(c, vec3f(1.0, 0.42, 0.60), smoothstep(0.52, 0.84, y));
    return mix(c, vec3f(1.0, 0.93, 0.84), smoothstep(0.80, 1.0, y));
}

fn grade(c: vec3f, l: Look) -> vec3f {
    var x = max(c - l.low, vec3f(0.0)) / (l.high - l.low);
    let y = luma(x);
    let hard = mix(2.0 * x * y, 1.0 - 2.0 * (1.0 - min(x, vec3f(1.0))) * (1.0 - min(y, 1.0)), smoothstep(0.35, 0.65, y));
    x = mix(x, pow(max(mix(vec3f(luma(hard)), hard, 0.35), vec3f(0.0)), vec3f(1.35)), l.bleach);
    x = mix(x, purples(y), l.purple);
    let power = exp2(l.stops);
    x *= power;
    // Rolls off towards white instead of clipping.
    return x / (1.0 + x * max(1.0 - 1.0 / power, 0.0) * 0.7);
}

fn plain(q: vec2f, wide: f32, late: bool) -> vec3f {
    if late { return textureSampleLevel(fresh, smooth_mirror, q * lens.y / vec2f(wide, 1.0) + 0.5, 0.0).rgb; }
    return textureSampleLevel(old, smooth_mirror, q * lens.x / vec2f(wide, 1.0) + 0.5, 0.0).rgb;
}
fn olden(q: vec2f, wide: f32) -> vec3f { return grade(plain(q, wide, false), before); }
fn newer(q: vec2f, wide: f32) -> vec3f { return grade(plain(q, wide, true), after); }

// The brightest part of the old screen nearby, or the darkest for a `sign` of -1. Shapes grow into each other.
fn spread(q: vec2f, wide: f32, reach: f32, sign: f32) -> vec3f {
    var best = plain(q, wide, false);
    var most = luma(best) * sign;
    for (var i = 0; i < 18; i++) {
        let outer = i >= 6;
        let a = f32(i) * select(1.0472, 0.5236, outer) + 0.26;
        let c = plain(q + vec2f(cos(a), sin(a)) * reach * select(0.5, 1.0, outer), wide, false);
        let y = luma(c) * sign;
        if y > most { best = c; most = y; }
    }
    return grade(best, before);
}

// From 0 to 1: creeps, then rushes over and comes to rest slowly. The rush is earlier the smaller `k`.
fn rush(x: f32, k: f32) -> f32 {
    let t = clamp(x, 0.0, 1.0);
    let a = t * t * t * t;
    return a / (a + k * (1.0 - t) * (1.0 - t) + 1e-7);
}
// Up from `a` to `b` and down again until `c`.
fn swing(t: f32, a: f32, b: f32, c: f32) -> f32 { return smoothstep(a, b, t) * (1.0 - smoothstep(b, c, t)); }
// Dies away from 1, starting at `begin`.
fn fading(t: f32, begin: f32, speed: f32) -> f32 {
    let x = max(t - begin, 0.0) / (1.0 - begin);
    return exp(-speed * x) * (1.0 - x * x * x);
}

// Noise without clumps, for spreading samples. It changes every frame, so the eye evens it out.
fn grain(pixel: vec2f) -> f32 {
    let p = pixel + 5.588238 * floor(shift.t * 54.0);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

// Hides banding in the dark.
fn finish(c: vec3f, pixel: vec2f) -> vec4f { return vec4f(max(c + (grain(pixel + 17.0) - 0.5) / 255.0, vec3f(0.0)), 1.0); }

// The colors of a spectrum from 0 to 1. Evenly spaced ones add up to about white.
fn spectrum(x: f32) -> vec3f { return clamp(vec3f(1.5 - abs(4.0 * x - 0.6), 1.5 - abs(4.0 * x - 2.0), 1.5 - abs(4.0 * x - 3.4)), vec3f(0.0), vec3f(1.0)); }

// Water around the wave front: its height and its slope along the radius. `x` is how far behind the front.
fn swell(x: f32) -> vec2f {
    let crest = exp(-x * x * 150.0);
    let tail = 0.075 * exp(-x * 5.5) * smoothstep(0.02, 0.24, x);
    return vec2f(crest + tail * cos(x * 34.0), -300.0 * x * crest - tail * 34.0 * sin(x * 34.0));
}

fn ripple(q: vec2f, wide: f32, pixel: vec2f) -> vec3f {
    let forward = shift.falls > 0.5;
    let time = shift.t;
    let run = rush((time - 0.06) / 0.94, 0.024);
    let t = select(1.0 - run, run, forward);
    let far = length(q);
    let dir = q / max(far, 1e-4);
    // Not quite round.
    let wobble = (0.055 * (field(dir * 1.4 + 9.0 + some(1.0) * 20.0) - 0.5) + 0.012 * (field(dir * 4.0 + 3.0) - 0.5)) * smoothstep(0.0, 0.3, t);
    let reach = mix(-0.16, 1.22, t) + wobble;
    let x = reach - far;
    // How far the wave has passed, seen from the new screen.
    let passed = select(-x, x, forward);
    // A weaker one follows it.
    let first = swell(passed);
    let second = swell(passed - 0.34);
    let wave = first + 0.38 * second * smoothstep(0.30, 0.45, time);
    let power = smoothstep(0.02, 0.24, time) * smoothstep(0.82, 0.48, time) * 1.25;
    let slope = wave.y * select(-1.0, 1.0, forward) * power;
    let bend = dir * slope * 0.0088 * smoothstep(-0.05, 0.30, reach);

    // The old screen sinks into purple and draws back. The new one comes out of the light of the wave.
    let breath = smoothstep(0.0, 0.24, time);
    let flash = fading(time, 0.30, 4.0);
    let close = exp(-max(passed, 0.0) * 2.6);
    before = Look(0.03 * breath, 1.0 - 0.10 * breath, 0.25 * breath, 0.92 * breath, -0.35 * breath + 1.1 * exp(-max(-passed, 0.0) * 9.0) * power);
    after = Look(0.0, 1.0, 0.35 * flash, 0.40 * flash * close, 2.1 * flash * (0.30 + 0.70 * close));
    lens = vec2f(1.0 + select(-0.035, 0.045, forward) * breath * breath, 1.0 - select(-0.05, 0.07, forward) * fading(time, 0.26, 5.0));

    // On the way back the wave closes in, with the new screen outside.
    let shown = smoothstep(-0.004, 0.004, passed);
    var c = vec3f(0.0);
    var sum = vec3f(0.0);
    let jitter = grain(pixel);
    for (var i = 0; i < 10; i++) {
        let k = (f32(i) + jitter) / 10.0;
        let tint = spectrum(k);
        let at = q + bend * (0.80 + 0.40 * k) + dir * far * (k - 0.5) * 0.020 * flash * shown;
        var one = vec3f(0.0);
        if shown < 1.0 { one += olden(at, wide) * (1.0 - shown); }
        if shown > 0.0 { one += newer(at, wide) * shown; }
        c += one * tint;
        sum += tint;
    }
    c /= sum;
    // The dark closes in on the bright shapes before the wave.
    let eaten = swing(time, 0.02, 0.24, 0.42) * (1.0 - shown);
    if eaten > 0.02 { c = mix(c, spread(q + bend, wide, 0.0045 * eaten, -1.0), min(eaten * 4.0, 1.0)); }
    // Light from the upper left on the water.
    let n = normalize(vec3f(-dir * slope * 0.11, 1.0));
    let shine = pow(max(dot(n, normalize(vec3f(-0.40, -0.62, 0.72))), 0.0), 40.0);
    let back = pow(max(dot(n, normalize(vec3f(0.55, 0.60, 0.62))), 0.0), 24.0);
    let rim = pow(1.0 - n.z, 2.0);
    c *= 1.0 + power * (0.20 * wave.x - 0.55 * rim);
    c *= 1.0 - 0.45 * breath * (1.0 - shown) * smoothstep(0.25, 0.95, far);
    return c + power * (vec3f(1.0, 0.95, 0.90) * shine * 0.55 + vec3f(0.70, 0.22, 0.75) * back * 0.22 + vec3f(1.0, 0.86, 0.95) * (exp(-passed * passed * 9000.0) * 0.30 + exp(-abs(passed) * 26.0) * 0.16));
}

fn flare(q: vec2f, wide: f32, pixel: vec2f) -> vec3f {
    let way = select(-1.0, 1.0, shift.falls > 0.5);
    let lean = 0.16;
    let reach = wide * 0.5 + 0.55;
    let time = shift.t;
    // Waits just outside the screen, then cuts across.
    let front = mix(-reach + 0.28, reach + 0.20, rush((time - 0.05) / 0.95, 0.016));
    let d = (q.x + q.y * lean) * way - front;
    let breath = smoothstep(0.0, 0.22, time);
    let life = smoothstep(0.02, 0.24, time) * smoothstep(0.82, 0.50, time);
    let near = exp(-abs(d) * 3.4) * life;

    // Ahead of the light the picture is bleached and dark. Behind it the new one is still burnt in.
    let flash = fading(time, 0.32, 3.6);
    let close = exp(min(d, 0.0) * 1.5);
    before = Look(0.07 * breath, 1.0 - 0.08 * breath, 0.92 * breath, 0.0, -0.45 * breath + 1.6 * near);
    after = Look(0.03 * flash, 1.0, 0.75 * flash, 0.22 * flash * (1.0 - close), 2.5 * flash * (0.25 + 0.75 * close));
    lens = vec2f(1.0 - 0.025 * breath, 1.0 - 0.03 * fading(time, 0.30, 5.0));

    // Both screens are drawn out along the way of the light, more so close to it.
    let long = 0.70 * max(near - 0.03, 0.0) + 0.05 * fading(time, 0.34, 7.0) * step(d, 0.0) * step(0.34, time);
    let glide = vec2f(way * 0.060 * fading(time, 0.32, 5.5), 0.0);
    let jitter = grain(pixel);
    var soft = vec3f(0.0);
    var hot = vec3f(0.0);
    for (var i = 0; i < 30; i++) {
        let k = (f32(i) + jitter) / 30.0;
        let at = q - vec2f(way * long * k * select(-1.0, 1.0, d > 0.0), 0.0);
        var one = vec3f(0.0);
        if d > 0.0 { one = olden(at, wide); } else { one = newer(at + glide, wide); }
        soft += one * (1.0 - 0.6 * k);
        // Only the brightest parts leave streaks.
        hot += one * one * one * (1.0 - k);
    }
    soft /= 21.0;
    hot /= 15.0;
    let heat = near * near;
    var c = soft * (1.0 + 0.6 * heat) + hot * 2.4 * heat;
    // Bright shapes swell before it comes.
    let swollen = swing(time, 0.02, 0.24, 0.50) * smoothstep(0.22, 0.04, near);
    if d > 0.0 && swollen > 0.02 { c = mix(c, spread(q, wide, 0.0060 * swollen, 1.0), min(swollen * 4.0, 1.0)); }
    // The bar itself, white in the middle, with a warm and a violet side.
    let bow = 1.0 - 2.4 * q.y * q.y;
    let core = exp(-abs(d) * mix(330.0, 110.0, bow));
    let halo = exp(-abs(d) * 13.0) * bow;
    let side = smoothstep(-0.16, 0.16, d);
    let tint = mix(vec3f(1.0, 0.40, 0.14), vec3f(0.60, 0.14, 0.85), side);
    c += life * (vec3f(1.0, 0.95, 0.90) * core * 1.5 + tint * halo * 0.55 + tint * exp(-abs(d) * 2.6) * 0.16);
    // Fine streaks that the lens adds.
    let thread = pow(wave(q.y * 46.0 + some(3.0) * 90.0), 9.0) * wave(q.y * 190.0);
    c += life * mix(tint, vec3f(1.0), 0.5) * thread * exp(-abs(d) * 4.0) * 1.1;
    // One long line that stays for a moment.
    let trace = exp(-abs(q.y - 0.12) * 420.0) * 0.5 + exp(-abs(q.y - 0.12) * 60.0) * 0.10;
    return c + vec3f(0.75, 0.42, 1.0) * trace * swing(time, 0.24, 0.42, 0.80) * smoothstep(wide * 0.62, 0.1, abs(d + 0.25));
}

fn glass(q: vec2f, wide: f32, pixel: vec2f) -> vec3f {
    let way = select(-1.0, 1.0, shift.falls > 0.5);
    let time = shift.t;
    let lean = 0.10;
    let across = q.x + q.y * lean;
    let rib = 1.0 / 11.0;
    let place = across / rib;
    let id = floor(place) + 0.5;
    let u = (place - id) * 2.0;
    // Each rib starts a little after the one before it.
    let late = 0.24 * (0.5 + way * id * rib / (wide + lean)) + 0.02 * (hash(id + some(2.0)) - 0.5);
    let own = clamp((time - late) / (1.0 - 0.25), 0.0, 1.0);
    // It sets in slowly, turns over at once, and springs back into shape.
    let slide = rush(own, 0.030);
    let free = rush((own - 0.30) / 0.60, 0.035);
    let press = smoothstep(0.0, 0.30, own) * (1.0 - free) - 0.035 * swing(own, 0.56, 0.66, 0.84);

    let breath = smoothstep(0.0, 0.26, own);
    let flash = fading(own, 0.36, 4.2);
    before = Look(0.05 * breath, 1.0 - 0.18 * breath, 0.30 * breath, 0.80 * breath, -0.75 * breath);
    after = Look(0.02 * flash, 1.0, 0.0, 0.62 * flash, 1.7 * flash);
    lens = vec2f(1.0 + 0.03 * breath, 1.0 - 0.035 * fading(time, 0.30, 4.0));

    // A round rib squeezes a wide part of the picture into itself.
    let bow = u * (1.0 + 2.2 * u * u) * rib * 1.8 * press;
    let frost = 0.013 * max(press, 0.0);
    var c = vec3f(0.0);
    var sum = vec3f(0.0);
    let jitter = grain(pixel);
    let shown = smoothstep(0.35, 0.65, slide);
    for (var i = 0; i < 9; i++) {
        let k = (f32(i) + jitter) / 9.0;
        let tint = spectrum(k);
        let turn = (f32(i) + jitter) * 2.4;
        let blur = vec2f(cos(turn), sin(turn)) * sqrt(k) * frost;
        // The faster it slides, the more it smears.
        let smear = way * (k - 0.5) * 0.30 * slide * (1.0 - slide);
        let bend = bow * (0.84 + 0.38 * k) + smear;
        var one = vec3f(0.0);
        if shown < 1.0 { one += olden(q + vec2f(bend + way * 0.50 * slide * slide, 0.0) + blur, wide) * (1.0 - shown); }
        if shown > 0.0 { one += newer(q + vec2f(bend - way * 0.42 * (1.0 - slide), 0.0) + blur, wide) * shown; }
        c += one * tint;
        sum += tint;
    }
    c /= sum;
    // Light catches one side of every rib, the other lies in shadow.
    let edge = 1.0 - abs(u);
    let unit = 2.0 / (rib * f32(textureDimensions(old).y));
    let bright = exp(-pow((u + 0.55) * 3.6, 2.0)) * 0.12 + exp(-pow((u + 0.84) * 24.0, 2.0)) * 0.55 + exp(-pow((u - 0.70) * 16.0, 2.0)) * 0.10;
    let dark = smoothstep(0.30, 1.0, u) * 0.60 + smoothstep(0.06 + unit, 0.0, edge) * 0.35;
    let there = max(press, 0.0);
    let glint = swing(own, 0.24, 0.40, 0.72);
    c *= 1.0 - dark * there;
    c += mix(vec3f(0.80, 0.55, 1.0), vec3f(1.0, 0.95, 0.92), glint) * bright * (0.35 * there + 1.5 * glint);
    return c;
}

// Smoother than `field`, so its slope has no creases.
fn soft_field(p: vec2f) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let h = vec4f(knot(i), knot(i + vec2f(1.0, 0.0)), knot(i + vec2f(0.0, 1.0)), knot(i + 1.0));
    return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y);
}

// Brightness and slope of the picture along a line, smoothed, for the ridges.
struct Rise { high: f32, slope: f32, ink: vec3f }

fn rise(at: vec2f, wide: f32, late: bool) -> Rise {
    let near = vec2f(0.0060, 0.0);
    let far = vec2f(0.0200, 0.0);
    let a = plain(at - far, wide, late);
    let b = plain(at - near, wide, late);
    let c = plain(at + near, wide, late);
    let d = plain(at + far, wide, late);
    let l = vec3f(0.30, 0.55, 0.15);
    let left = 0.36 * a + 0.64 * b;
    let right = 0.36 * d + 0.64 * c;
    return Rise(0.5 * dot(left + right, l), dot(right - left, l) / 0.0221, 0.5 * (b + c));
}

fn ridges(q0: vec2f, wide: f32) -> vec3f {
    let way = select(-1.0, 1.0, shift.falls > 0.5);
    let t = shift.t;
    let lines = smoothstep(0.08, 0.26, t) * smoothstep(0.74, 0.56, t);
    // They shoot up, hang for a moment and drop flat.
    let high = rush((t - 0.08) / 0.62, 0.016) * (1.0 - rush((t - 0.42) / 0.50, 0.10));
    let breath = smoothstep(0.0, 0.20, t);
    let flash = fading(t, 0.56, 3.4);
    before = Look(0.20 * breath, 1.0 - 0.16 * breath, 0.95 * breath, 0.0, -0.35 * breath);
    after = Look(0.10 * flash, 1.0, 0.50 * flash, 0.55 * flash, 1.6 * flash);
    lens = vec2f(1.0 - 0.02 * breath, 1.0);
    // The camera leans over the picture.
    let q = (q0 + vec2f(0.0, 0.09 * high)) * (1.0 - high * (0.10 + 0.34 * q0.y));
    // The new picture comes in from the middle. Where it meets the old one the lines are flat.
    let x = (rush((t - 0.16) / 0.84, 0.045) * 1.30 - 0.10) * wide * 0.5 - abs(q.x);
    let late = x > 0.0;
    let flat_ = smoothstep(0.0, 0.11, abs(x));
    let spark = exp(-x * x * 500.0) * lines;
    let gap = 1.0 / 58.0;
    let px = 1.0 / f32(textureDimensions(old).y);
    var c = vec3f(0.0);
    var open = 1.0;
    // From the nearest line backwards. Each hides what is behind it.
    let first = floor(q.y / gap);
    for (var i = 7; i >= 0; i--) {
        let y = (first + f32(i)) * gap;
        let h = rise(vec2f(q.x, y), wide, late);
        let sway = soft_field(vec2f(q.x * 6.0 + way * (t * 5.0 + 3.0 * rush(t, 0.05)), y * 7.0 + 3.0));
        let tall = high * flat_;
        let top = y - tall * (0.048 * h.high + 0.085 * sway * sway);
        // Across the line, also where it is steep.
        let steep = abs(tall * 0.048 * h.slope);
        let d = (q.y - top) / sqrt(1.0 + steep * steep);
        let thin = max(0.00105, px);
        let line = exp(-d * d / (thin * thin)) + 0.20 * exp(-abs(d) * 220.0);
        // Steep parts pile up, so they are fainter.
        let calm = mix(1.0, 0.40, smoothstep(0.7, 3.0, steep));
        let strong = max(max(h.ink.r, h.ink.g), max(h.ink.b, 0.02));
        let ink = mix(h.ink / strong, purples(0.30 + 0.62 * strong), 0.50);
        let glow = ink * (0.16 + 1.25 * sqrt(strong)) + vec3f(0.035, 0.028, 0.055);
        c += open * mix(glow, vec3f(1.0, 0.80, 0.62) * 1.5, spark * 0.75) * line * calm;
        open *= 1.0 - smoothstep(-px, px, q.y - top);
    }
    var flat_one = vec3f(0.0);
    // The dark eats the picture until only the brightest shapes are left.
    let eaten = 0.0080 * breath;
    if late { flat_one = newer(q, wide); } else if eaten > 0.0004 { flat_one = spread(q, wide, eaten, -1.0); } else { flat_one = olden(q, wide); }
    return mix(flat_one, c, lines);
}

// One entry point for each style, as compiling them all in one takes several seconds.
struct Spot { q: vec2f, wide: f32 }

fn spot(position: vec4f) -> Spot {
    let size = vec2f(textureDimensions(old));
    return Spot((position.xy - size * 0.5) / size.y, size.x / size.y);
}

@fragment
fn show_sort(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return vec4f(sorted(vec2u(position.xy)), 1.0);
}

@fragment
fn show_roll(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return vec4f(roll(s.q, s.wide), 1.0);
}

@fragment
fn show_tear(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return vec4f(tear(s.q, s.wide), 1.0);
}

@fragment
fn show_spin(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return vec4f(spin(s.q, s.wide), 1.0);
}

@fragment
fn show_crate(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return vec4f(dig(s.q, s.wide), 1.0);
}

@fragment
fn show_ripple(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return finish(ripple(s.q, s.wide, position.xy), position.xy);
}

@fragment
fn show_flare(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return finish(flare(s.q, s.wide, position.xy), position.xy);
}

@fragment
fn show_glass(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return finish(glass(s.q, s.wide, position.xy), position.xy);
}

@fragment
fn show_ridges(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let s = spot(position);
    return finish(ridges(s.q, s.wide), position.xy);
}
