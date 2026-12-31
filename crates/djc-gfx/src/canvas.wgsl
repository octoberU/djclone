// Evaluates every shape in a djc_ui::Canvas. Colors are display-referred with premultiplied output, so an alpha of
// zero with a non-zero color adds light. Appended to `ink.wgsl`.

struct Globals {
    size: vec2f,
    pixel: vec2f, // canvas units per output pixel
}

struct Shape {
    half: vec2f,
    radius: f32,
    kind: u32,
    fill0: vec4f,
    fill1: vec4f,
    grad: vec4f,
    stroke: vec4f,
    glow: vec4f,
    params: vec4f,  // stroke width, glow radius, softness, additive
    pattern: vec4f, // id, pitch, strength, glyph spread
    k: vec4f,
    atlas: vec4f,
    clip: vec4f,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<storage, read> shapes: array<Shape>;
@group(0) @binding(2) var glyphs: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var posters: texture_2d_array<f32>;
@group(0) @binding(5) var logo: texture_2d<f32>;
@group(0) @binding(6) var art: sampler;

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) alpha: f32,
    @location(2) @interpolate(flat) id: u32,
    @location(3) place: vec2f,
}

@vertex
fn vs(@location(0) pos: vec3f, @location(1) local: vec2f, @location(2) alpha: f32, @location(3) id: u32, @location(4) place: vec2f) -> Varying {
    var out: Varying;
    let xy = pos.xy / globals.size * 2.0;
    out.position = vec4f(xy.x - pos.z, pos.z - xy.y, 0.0, pos.z);
    out.local = local;
    out.alpha = alpha;
    out.id = id;
    out.place = place;
    return out;
}

const TAU = 6.2831853;

fn star(p0: vec2f, r: f32) -> f32 {
    // Five-pointed star, inner radius 0.45.
    let k1 = vec2f(0.809016994, -0.587785252);
    let k2 = vec2f(-k1.x, k1.y);
    var p = vec2f(abs(p0.x), -p0.y);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    let ba = 0.45 * vec2f(-k1.y, k1.x) - vec2f(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

fn triangle(p: vec2f, half: vec2f, r: f32) -> f32 {
    // Points right.
    let n = normalize(vec2f(half.y, 2.0 * half.x));
    let q = vec2f(p.x, abs(p.y));
    return max(dot(q - vec2f(half.x, 0.0), n), -p.x - half.x) - r;
}

fn arc(p: vec2f, r: f32, k: vec4f) -> f32 {
    let mid = r - k.z * 0.5;
    let ring = abs(length(p) - mid) - k.z * 0.5;
    if k.y >= 1.0 { return ring; }
    // Angle in turns from the middle of the sweep, clockwise from the top.
    let turn = fract(atan2(p.x, -p.y) / TAU - k.x - k.y * 0.5 + 0.5) - 0.5;
    let past = (abs(turn) - k.y * 0.5) * TAU * length(p);
    return max(ring, past);
}

fn splat(p: vec2f, r: f32, seed: f32) -> f32 {
    let a = atan2(p.y, p.x);
    let l = length(p);
    let around = vec2f(cos(a), sin(a));
    let spikes = pow(inoise(around * 5.0 + seed), 3.0) * 1.1 + 0.25 * inoise(around * 14.0 + seed * 3.0);
    var d = l - r * (0.32 + 0.55 * spikes);
    // Loose drops around the edge.
    let cell = p / r * 7.0 + seed;
    let id = floor(cell);
    let c = fract(cell) - 0.5 - (vec2f(ihash(id), ihash(id + 7.7)) - 0.5) * 0.6;
    let size = 0.38 * ihash(id + 3.1) * smoothstep(1.0, 0.3, l / r);
    if ihash(id + 9.4) > 0.55 { d = min(d, (length(c) - size) * r / 7.0); }
    return d;
}

fn over(top: vec4f, under: vec4f) -> vec4f {
    return top + under * (1.0 - top.a);
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn triangle_at(p: vec2f, a: vec2f, b: vec2f, c: vec2f) -> f32 {
    let e0 = b - a;
    let e1 = c - b;
    let e2 = a - c;
    let v0 = p - a;
    let v1 = p - b;
    let v2 = p - c;
    let q0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let q1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let q2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let way = sign(e0.x * e2.y - e0.y * e2.x);
    let d = min(min(vec2f(dot(q0, q0), way * (v0.x * e0.y - v0.y * e0.x)), vec2f(dot(q1, q1), way * (v1.x * e1.y - v1.y * e1.x))), vec2f(dot(q2, q2), way * (v2.x * e2.y - v2.y * e2.x)));
    return -sqrt(d.x) * sign(d.y);
}

// Part of a lane, in thousandths of a world unit, x across and y along it. Fitted to cross-sections of the reference
// video: an outline 5.2 inside the edge, a band 10.4 to both sides, and light falling off to 36.
//   grad: its place across below and above the joint, where the joint is, half its depth (0 for none)
//   pattern: where it is lit from and to, 1 if the joint is a spike, which leads to the second place and back
//   atlas: distortion next to the knob after a mistake: a clock, how strong it is, how far up it reaches
//   radius to half.y: split open by an effect
fn beam(s: Shape, place: vec2f, unit: f32) -> vec4f {
    // The lane bends and tears as if its light was pushed around by noise, from the knob (0) upwards.
    let torn = s.atlas.y * (1.0 - smoothstep(0.30 * s.atlas.z, s.atlas.z, place.y)) * smoothstep(0.0, 0.16 * s.atlas.z, place.y);
    var p = place;
    if torn > 0.0 { p.x += torn * tremble(place.y, s.atlas.x); }
    // Seen at a slant, so what runs across is drawn thicker.
    let slant = 1.6;
    let inside = min(p.y - s.radius, s.half.y - p.y);
    let open = 10.4 * clamp(inside / 62.0, 0.0, 1.0) * step(s.radius + 0.001, s.half.y);
    let wide = 10.4 + open;
    let joint = s.grad;
    let spike = s.pattern.z > 0.5;
    let stepped = joint.w > 0.0 && !spike;
    let below = vec2f(p.x - joint.x, (p.y - clamp(p.y, s.pattern.x, select(s.pattern.y, joint.z, stepped))) / slant);
    var middle = length(below);
    var d = middle - wide;
    if stepped {
        let above = length(vec2f(p.x - joint.y, (p.y - clamp(p.y, joint.z, s.pattern.y)) / slant));
        let low = min(joint.x, joint.y);
        let high = max(joint.x, joint.y);
        let half = vec2f((high - low) * 0.5 + wide, joint.w / slant);
        let round = 3.0;
        let q = abs(vec2f(p.x - (low + high) * 0.5, (p.y - joint.z) / slant)) - half + round;
        let block = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - round;
        let across = length(vec2f(p.x - clamp(p.x, low, high), (p.y - joint.z) / slant));
        d = smin(smin(d, block, 4.0), above - wide, 4.0);
        middle = min(min(middle, above), across);
    } else if joint.w > 0.0 {
        let base = joint.x - sign(joint.y - joint.x) * wide;
        let at = vec2f(p.x, (p.y - joint.z) / slant);
        d = smin(d, triangle_at(at, vec2f(base, -joint.w / slant), vec2f(base, joint.w / slant), vec2f(joint.y + sign(joint.y - joint.x) * 14.0, 0.0)), 4.0);
    }
    let aa = clamp(fwidth(d), 1e-3, 4.0 * unit);
    let band = 1.0 - smoothstep(-aa, aa, d);
    let split = open / 10.4;
    // The outline, and in the open part a third line that starts a little later.
    let rail = exp(-pow((-d - 5.2 + 2.6 * split) / max(1.9, aa * 0.7), 2.0));
    let third = (1.0 - smoothstep(4.6 - unit, 4.6 + unit, length(vec2f(middle, max(76.0 - inside, 0.0))))) * step(0.001, open);
    let solid = mix(1.0, 0.62, max(split, 0.9 * smoothstep(9.0, 14.0, -d)));
    let bright = clamp(max(rail, third), 0.0, 1.0) * s.k.z;
    let color = mix(s.fill0.rgb * solid, s.fill1.rgb, bright);
    let pulse = exp(-pow((p.y - s.k.x) / max(s.k.y, 1.0), 2.0)) * step(0.5, s.k.y);
    let fall = clamp(1.0 - d / (25.6 + s.params.y), 0.0, 1.0);
    let light = s.glow.rgb * s.glow.a * fall * mix(1.0, fall, 0.35) * (1.0 - band) * (1.0 + pulse);
    let body = vec4f(mix(color, vec3f(1.0), pulse * 0.85) * s.fill0.a, s.fill0.a) * band;
    if torn <= 0.0 { return body + vec4f(light, 0.0); }
    // Parts of it drop out, and loose strands of light come off to the sides.
    let gone = torn * smoothstep(0.52, 0.80, inoise(vec2f(place.y / 13.0 - s.atlas.x * 21.0, floor(s.atlas.x * 24.0) * 7.3 + place.x / 22.0)));
    let middle_x = select(joint.x, joint.y, stepped && place.y > joint.z);
    var loose = 0.0;
    for (var i = 0; i < 2; i++) {
        let n = f32(i);
        let off = place.x - middle_x + 1.9 * tremble(place.y + 170.0 + 90.0 * n, s.atlas.x * (1.3 + 0.4 * n) + 9.0 * n);
        let flicker = smoothstep(0.35, 0.75, inoise(vec2f(place.y / 34.0 + 31.0 * n, s.atlas.x * 15.0)));
        loose += (exp(-off * off / 5.0) + 0.22 * exp(-abs(off) / 9.0)) * flicker;
    }
    return body * (1.0 - 0.75 * gone) + vec4f(light * (1.0 - 0.5 * gone) + mix(s.glow.rgb, s.fill1.rgb, 0.45) * loose * torn * 0.85 * s.fill0.a, 0.0);
}

// How far noise pushes a lane sideways, in local units.
fn tremble(y: f32, clock: f32) -> f32 {
    let slow = inoise(vec2f(y / 46.0 - clock * 9.0, clock * 6.0)) - 0.5;
    let fast = inoise(vec2f(y / 15.0 + clock * 17.0, clock * 14.0 + 50.0)) - 0.5;
    let sharp = inoise(vec2f(y / 5.0, floor(clock * 30.0) * 3.7)) - 0.5;
    return 34.0 * slow + 17.0 * fast + 6.0 * sharp;
}

// Fire that burns off an edge: a white line, then tongues of the first color that thin out into the second.
fn flame(s: Shape, p: vec2f) -> vec4f {
    let time = s.k.x;
    let along = p.y * 9.0;
    let x = max(p.x, 0.0);
    let bend = along + 0.9 * (ifbm(vec2f(along * 0.9 - time * 1.3, x * 2.0 - time * 2.4)) - 0.5) * x * 2.6;
    let tongue = ifbm(vec2f(bend * 2.2, x * 1.7 - time * 3.1));
    let lick = ifbm(vec2f(bend * 5.0 + 9.0, x * 3.0 - time * 4.7));
    let outside = smoothstep(-0.02, 0.02, p.x);
    let heat = clamp((1.5 * tongue + 0.55 * lick - 0.42) * (1.0 - x) - 0.45 * x, 0.0, 1.0) * outside;
    let line = exp(-p.x * p.x * 900.0);
    let haze = exp(-abs(p.x) * select(14.0, 4.0, p.x > 0.0)) * 0.22;
    let hot = smoothstep(0.30, 0.95, heat);
    var c = mix(s.fill1.rgb, s.fill0.rgb, smoothstep(0.05, 0.40, heat)) * smoothstep(0.02, 0.45, heat);
    c = mix(c, vec3f(1.0), 0.8 * hot * hot) + s.fill0.rgb * (haze + line) + vec3f(0.7) * line;
    return vec4f(c * s.k.y * s.fill0.a, 0.0);
}

fn bump(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    return exp(-d * d);
}

// The record under the highway. Local is (radius, angle), in units of the solved camera.
fn vinyl(p: vec2f, rotation: f32, turned: f32) -> vec4f {
    let r = p.x;
    let a = p.y;
    let pr = max(fwidth(r), 1e-5);
    let sheen = bump(a, 0.150, 0.082);
    let wide = bump(a, 0.150, 0.125);
    var v = 0.0;
    // Grooves: streaks of constant radius that catch the light where the record faces it.
    let area = smoothstep(4.890, 4.900, r) * (1.0 - smoothstep(5.464, 5.472, r));
    let fine = inoise(vec2f(r * 900.0, a * 9.0)) * 0.6 + inoise(vec2f(r * 330.0, a * 5.0 + 40.0)) * 0.8;
    // The light stays while the record turns under it, so lighter and darker stretches drift past.
    let g = a + turned;
    let drift = 0.45 + 1.1 * inoise(vec2f(r * 95.0, g * 15.0 + 7.0));
    let coarse = inoise(vec2f(r * 60.0, 3.0));
    v += area * sheen * pow(fine * 0.72, 2.2) * (0.09 + 0.22 * coarse) * drift;
    // A few faint longer glints make the turning readable without drawing the eye from the notes.
    v += area * wide * 0.050 * pow(inoise(vec2f(r * 210.0, g * 26.0)), 6.0);
    // Smooth bands at the inner and outer edge of the pressed area.
    v += 0.155 * smoothstep(4.750, 4.892, r) * (1.0 - smoothstep(4.892, 4.896, r)) * bump(a, 0.150, 0.030 + 0.045 * smoothstep(4.76, 4.89, r));
    v += 0.150 * smoothstep(5.462, 5.480, r) * (1.0 - smoothstep(5.492, 5.497, r)) * bump(a, 0.155, 0.058);
    // Hairlines between the lanes.
    let lines = array<f32, 4>(4.9725, 5.0800, 5.2150, 5.3900);
    for (var i = 0; i < 4; i++) {
        let d = abs(r - lines[i]);
        let w = max(0.0009, pr * 0.7);
        v += 0.16 * wide * exp(-pow(d / w, 2.0)) * min(1.0, 0.0011 / w);
    }
    var color = vec3f(v);
    // Rim of the platter.
    if r > 5.494 {
        color += vec3f(0.30 * bump(r, 5.4990, max(0.0030, pr)) * (0.35 + 0.65 * bump(a, 0.03, 0.10)));
        // Columns of strobe dots: small, small, large, small, with hairlines between them.
        let columns = array<vec4f, 4>(vec4f(5.5120, 0.0030, 2.0, 0.0), vec4f(5.5205, 0.0030, 2.0, 0.5), vec4f(5.5325, 0.0062, 1.0, 0.0), vec4f(5.5450, 0.0032, 2.0, 0.5));
        let along = (a + rotation) * 5.52 / 0.0345;
        let e = max(fwidth(along) * 1.6, 0.10);
        var dots = 0.0;
        for (var i = 0; i < 4; i++) {
            let k = columns[i];
            let y = (fract(along * k.z + k.w) - 0.5) / 0.36;
            let x = (r - k.x) / k.y;
            let d = length(vec2f(x, y));
            // Domed: brighter toward the outer upper edge.
            dots = max(dots, (1.0 - smoothstep(1.0 - e * k.z, 1.0 + e, d)) * (0.72 + 0.35 * clamp(x * 0.6 + y * 0.5, -1.0, 1.0)));
        }
        let lit = bump(a, 0.055, 0.030);
        var line = 0.0;
        let hair = array<f32, 4>(5.5065, 5.5165, 5.5255, 5.5400);
        for (var i = 0; i < 4; i++) { line += bump(r, hair[i], max(0.0011, pr * 0.6)); }
        line += 1.6 * bump(r, 5.5515, max(0.0016, pr * 0.6));
        color += vec3f(line * (0.07 + 0.22 * bump(a, 0.12, 0.05)));
        color = mix(color, vec3f(0.80, 0.13, 0.08) * (0.25 + 0.75 * lit), dots * clamp(lit * 1.5, 0.0, 1.0));
    }
    let edge = smoothstep(4.746 - pr, 4.746 + pr, r) * (1.0 - smoothstep(5.558 - pr, 5.558 + pr, r));
    let alpha = edge * (1.0 - smoothstep(0.300, 0.385, a));
    return vec4f(color * alpha, alpha);
}

// Brushed metal ring: brightness depends on angle, as on a turned knob.
fn metal(s: Shape, p: vec2f, aa: f32) -> vec4f {
    let l = length(p) / s.radius;
    let e = aa / s.radius;
    let a = atan2(p.y, p.x);
    let inner = s.k.x;
    let sweep = 0.60 + 0.22 * cos(2.0 * a + 1.1) + 0.13 * cos(3.0 * a - 0.6) + 0.10 * sin(a);
    let bevel = smoothstep(inner, mix(inner, 1.0, 0.35), l) * (1.0 - 0.45 * smoothstep(mix(inner, 1.0, 0.72), 1.0, l));
    let rim = exp(-pow((l - 0.965) / 0.022, 2.0));
    let v = sweep * (0.55 + 0.45 * bevel) + rim * 0.45;
    let cover = smoothstep(inner - e, inner + e, l) * (1.0 - smoothstep(1.0 - e, 1.0 + e, l));
    return vec4f(s.fill0.rgb * v, 1.0) * cover * s.fill0.a;
}

// Direction of the main light in the menus.
const LIGHT = vec2f(0.45, -0.893);

fn record(s: Shape, p: vec2f, aa: f32) -> vec4f {
    let l = length(p) / s.radius;
    let e = aa / s.radius;
    let toward = dot(p / max(length(p), 1e-4), LIGHT);
    let sin_cos = vec2f(sin(s.k.x), cos(s.k.x));
    // The same place on the record while it turns.
    let q = vec2f(p.x * sin_cos.y + p.y * sin_cos.x, p.y * sin_cos.y - p.x * sin_cos.x) / s.radius;

    // Round grooves reflect a lamp as two fans, toward it and away from it.
    let near = smoothstep(-0.3, 0.3, toward);
    let fan = pow(abs(toward), 26.0) * mix(0.50, 1.0, near);
    let wide = pow(abs(toward), 5.0) * mix(0.45, 1.0, near);
    let fine_fade = clamp(0.8 / (240.0 * e), 0.0, 1.0);
    let ridges = mix(0.5, inoise(vec2f(l * 240.0, 2.0)), fine_fade) * 0.65 + inoise(vec2f(l * 46.0, 9.0)) * 0.45;
    // The cut varies around the record, so the fans flicker.
    let cut = 0.75 + 0.5 * inoise(q * 9.0 + vec2f(l * 30.0));
    var v = 0.020 + (fan * 0.34 + wide * 0.085) * (0.35 + ridges) * cut;
    // Smooth vinyl between tracks, before the label and at the edge: darker, with a sharper highlight.
    var smooth_part = smoothstep(0.402 + e, 0.396, l) + smoothstep(0.952, 0.958 + e, l);
    let gaps = array<f32, 3>(0.530, 0.665, 0.812);
    for (var i = 0; i < 3; i++) { smooth_part += 1.0 - smoothstep(0.0030, 0.0030 + e + 0.001, abs(l - gaps[i])); }
    v = mix(v, 0.012 + 0.24 * pow(abs(toward), 90.0) * mix(0.4, 1.0, near), clamp(smooth_part, 0.0, 1.0));
    // Highlight on the rounded rim.
    v += exp(-pow((l - 0.986) / 0.0065, 2.0)) * (0.06 + 0.38 * pow(max(toward, 0.0), 2.0) + 0.10 * pow(max(-toward, 0.0), 6.0));
    var color = vec3f(v);

    // The label: its print turns, the light on it does not.
    let m = q / 0.345;
    let edge = e / 0.345;
    let shade = 0.88 + 0.26 * dot(p, LIGHT) / (s.radius * 0.345);
    var paper = s.fill0.rgb;
    let line = max(edge, 0.006);
    paper *= 1.0 - 0.45 * smoothstep(0.24 - line, 0.24 + line, m.y);
    paper *= 1.0 - 0.45 * (1.0 - smoothstep(0.010, 0.010 + line, abs(length(m) - 0.93)));
    let name = sbox(m - vec2f(0.0, -0.50), vec2f(0.44, 0.075), 0.02);
    let under = min(sbox(m - vec2f(0.0, -0.31), vec2f(0.30, 0.028), 0.01), min(sbox(m - vec2f(0.0, 0.46), vec2f(0.46, 0.022), 0.01), sbox(m - vec2f(0.0, 0.60), vec2f(0.34, 0.022), 0.01)));
    paper = mix(paper, vec3f(0.93), 0.9 * (1.0 - smoothstep(-line, line, name)));
    paper = mix(paper, vec3f(0.93), 0.45 * (1.0 - smoothstep(-line, line, under)));
    color = mix(color, paper * shade, 1.0 - smoothstep(0.345 - e, 0.345 + e, l));
    // The spindle.
    let pin = p / (s.radius * 0.027);
    let steel = vec3f(0.34 + 0.40 * clamp(dot(pin, LIGHT), -0.7, 1.0));
    color = mix(color, vec3f(0.02), 1.0 - smoothstep(0.034 - e, 0.034 + e, l));
    color = mix(color, steel, 1.0 - smoothstep(0.027 - e, 0.027 + e, l));
    return vec4f(color, 1.0) * (1.0 - smoothstep(1.0 - e, 1.0 + e, l)) * s.fill0.a;
}

fn corners(p: vec2f, half: vec2f, k: vec4f) -> f32 {
    let side = select(k.wz, k.xy, p.y < 0.0);
    return sbox(p, half, select(side.x, side.y, p.x > 0.0));
}

// Glowing glass: bright along the edges and under the lid, with slow currents rising in it.
fn glass(s: Shape, p: vec2f, aa: f32) -> vec4f {
    let t = s.k.x;
    let inside = min(s.half.x - abs(p.x), s.half.y - abs(p.y));
    let up = s.half.y - p.y;
    let rim = exp(-inside / 3.5) * 0.65 + exp(-inside / 17.0) * 0.34;
    let currents = inoise(vec2f(p.x * 0.050 + 0.6 * sin(up * 0.02 + t), up * 0.026 - t * 0.85)) * inoise(vec2f(p.x * 0.022 + 7.0, up * 0.011 - t * 0.45));
    let pulse = pow(0.5 + 0.5 * sin(up * 0.021 - t * 2.4), 14.0);
    let lid = exp(-(p.y + s.half.y) / 46.0);
    let stripes = 0.03 * smoothstep(0.3, 0.7, abs(fract((p.x - p.y) / 11.0) - 0.5) * 2.0);
    let lit = (rim * 0.75 + 0.90 * currents * currents + 0.10 * pulse + 0.60 * lid + stripes) * s.k.y;
    let color = s.fill0.rgb + s.fill1.rgb * lit;
    let alpha = clamp(s.fill0.a + 0.35 * rim + 0.25 * lid, 0.0, 1.0);
    return vec4f(color * alpha, alpha) * clamp(0.5 + inside / aa, 0.0, 1.0);
}

// The kept artwork, or only its outline in the color of the fill.
fn printed(s: Shape, p: vec2f, across: vec2f, down: vec2f, aa: f32) -> vec4f {
    let size = s.half * 2.0;
    let uv = p / size + 0.5;
    var c: vec4f;
    if s.k.x < 0.0 { c = textureSampleGrad(logo, art, uv, across / size, down / size); } else { c = textureSampleGrad(posters, art, uv, i32(s.k.x), across / size, down / size); }
    let edge = min(s.half.x - abs(p.x), s.half.y - abs(p.y));
    c *= clamp(0.5 + edge / aa, 0.0, 1.0);
    if s.k.y > 0.5 {
        var a = c.a;
        if s.params.z > 0.0 {
            // A soft shadow samples a smaller mip level.
            let level = log2(max(s.params.z * 2.0, 1.0));
            if s.k.x < 0.0 { a = textureSampleLevel(logo, art, uv, level).a; } else { a = textureSampleLevel(posters, art, uv, i32(s.k.x), level).a; }
        }
        return vec4f(s.fill0.rgb, 1.0) * a * s.fill0.a;
    }
    return vec4f(c.rgb * s.fill0.rgb, c.a) * s.fill0.a;
}

// A record sleeve generated from a number: a few layouts, two inks and an accent.
fn sleeve(s: Shape, at: vec2f, unit: f32) -> vec4f {
    let p = at / s.half;
    let aa = unit / s.half.x;
    let seed = s.k.x;
    let inks = array<vec3f, 9>(RED, OCHRE, MAGENTA, TEAL, CREAM, PURPLE, ORANGE, ACID, DEEP);
    let first = i32(ihash(vec2f(seed, 1.0)) * 9.0);
    let ground = inks[first];
    let main_ = inks[(first + 1 + i32(ihash(vec2f(seed, 2.0)) * 7.9)) % 9];
    var accent = inks[(first + 4) % 9];
    if all(accent == main_) { accent = CREAM; }
    let r = vec4f(ihash(vec2f(seed, 3.0)), ihash(vec2f(seed, 4.0)), ihash(vec2f(seed, 5.0)), ihash(vec2f(seed, 6.0)));
    let c0 = (r.xy - 0.5) * 0.9;
    let q = turn(p - c0, (r.z - 0.5) * 1.6);
    var c = vec4f(ground, 1.0);
    // Always 0, but the compiler does not know. Otherwise it writes out every turn of the loops, which takes a second.
    let none = min(s.half.x, 0.0);
    switch i32(ihash(vec2f(seed, 7.0)) * 6.0) {
        case 0: {
            // Rays around a disc.
            c = tone(c, 0.5 - step(0.0, sin(atan2(q.y, q.x) * (7.0 + floor(r.w * 8.0)))), main_, 1.0, aa);
            c = lay(c, length(q) - 0.42, accent, 0.045, aa);
            c = lay(c, length(q) - 0.10, INK, 0.0, aa);
        }
        case 1: {
            // Sound waves, one behind the other.
            for (var i = 0.0; i < 9.0 + none; i += 1.0) {
                let y = -0.70 + i * 0.19;
                let swell = exp(-pow((p.x - c0.x) * 2.1, 2.0)) * (0.55 * ifbm(vec2f(p.x * 5.0 + i * 3.7, seed + i)) + 0.10);
                let d = (y - swell - p.y) * 0.45;
                c = lay(c, d, mix(ground, INK, 0.25 + 0.07 * i), 0.0, aa);
                c = tone(c, abs(d) - 0.0095, main_, 1.0, aa);
            }
        }
        case 2: {
            // A city at night.
            c = lay(c, length(p - c0 * vec2f(1.0, 0.5) + vec2f(0.0, 0.25)) - 0.45, accent, 0.04, aa);
            for (var i = 0.0; i < 7.0 + none; i += 1.0) {
                let x = -0.90 + i * 0.30;
                let h = -0.35 + 0.75 * ihash(vec2f(i, seed + 2.0));
                c = lay(c, max(abs(p.x - x) - 0.135, h - p.y), main_ * (0.55 + 0.45 * ihash(vec2f(i, seed))), 0.022, aa);
                let w = (p - vec2f(x, h)) / vec2f(0.085, 0.11);
                c = tone(c, max(max(abs(fract(w.x) - 0.5), abs(fract(w.y) - 0.5)) - 0.28, max(abs(p.x - x) - 0.11, h + 0.05 - p.y) * 9.0) * 0.1, mix(INK, accent, step(0.5, ihash(floor(w) + seed))), 1.0, aa);
            }
        }
        case 3: {
            // A bolt in a star.
            c = tone(c, 0.5 - step(0.5, fract((q.x + q.y) * 3.5)), main_, 0.55, aa);
            c = lay(c, sstar(q, 0.80, 9.0 + floor(r.w * 5.0), 0.62), main_, 0.050, aa);
            c = lay(c, sbolt(q, 0.52), accent, 0.045, aa);
        }
        case 4: {
            // Overlapping discs, printed out of register.
            c = lay(c, length(q - vec2f(-0.22, 0.0)) - 0.46, main_, 0.0, aa);
            let both = max(length(q - vec2f(-0.22, 0.0)) - 0.46, length(q - vec2f(0.24, 0.10)) - 0.46);
            c = lay(c, length(q - vec2f(0.24, 0.10)) - 0.46, accent, 0.0, aa);
            c = tone(c, both, INK, 1.0, aa);
            c = tone(c, max(both, abs(fract(q.y * 9.0) - 0.5) * 0.11 - 0.016), CREAM, 1.0, aa);
        }
        default: {
            // A record crossed by a stripe.
            c = tone(c, abs(q.y) - 0.30, main_, 1.0, aa);
            let l = length(q);
            c = lay(c, l - 0.60, INK, 0.0, aa);
            c = tone(c, max(abs(fract(l * 11.0) - 0.5) * 0.09 - 0.010, l - 0.58), vec3f(0.32, 0.27, 0.34), 1.0, aa);
            c = lay(c, l - 0.22, accent, 0.0, aa);
            c = lay(c, l - 0.035, INK, 0.0, aa);
        }
    }
    c = tone(c, -1.0, INK, 0.75 * dots(p, 0.050, dot(p, vec2f(0.25, 0.45)) + 0.02, aa), aa);
    // Wear: a ring from the record inside, and the edges.
    let l = length(p);
    let edge = 1.0 - max(abs(p.x), abs(p.y));
    let worn = smoothstep(0.030, 0.0, abs(l - 0.90)) * smoothstep(0.40, 0.75, inoise(p * 16.0 + seed)) * 0.35 + smoothstep(0.030, 0.0, edge) * smoothstep(0.30, 0.70, inoise(p * 22.0 + seed)) * 0.8;
    c = vec4f(mix(c.rgb, vec3f(0.86, 0.80, 0.72), worn) * (0.94 + 0.08 * inoise(p * 160.0)), 1.0);
    return vec4f(c.rgb * s.fill0.rgb, 1.0) * clamp(0.5 + edge / aa, 0.0, 1.0) * s.fill0.a;
}

// One brush stroke: ragged where it starts, dry where it ends.
fn brush(s: Shape, p: vec2f, aa: f32) -> vec4f {
    let seed = s.k.x;
    let x = p.x + s.half.x;
    let hair = p.y / s.half.y;
    let fine = inoise(vec2f(hair * 23.0 + seed * 5.0, x * 0.006 + seed));
    let lines = inoise(vec2f(hair * 9.0 + seed, x * 0.003 + 4.0));
    let end = 2.0 * s.half.x * s.k.y;
    let start = (12.0 + 26.0 * fine) * s.k.z;
    let stop = end - (18.0 + 90.0 * fine * lines) * s.k.z;
    let side = s.half.y * (0.93 - 0.10 * s.k.z * inoise(vec2f(x * 0.021, seed + sign(p.y) * 9.0)));
    var d = max(max(start - x, x - stop), abs(p.y) - side);
    // Bristles leave gaps toward the end.
    let dry = smoothstep(0.45, 1.0, x / max(end, 1.0));
    let gaps = smoothstep(0.30 + 0.35 * dry, 0.20 + 0.25 * dry, 0.65 * fine + 0.35 * inoise(vec2f(hair * 47.0, x * 0.012 + seed))) * dry * s.k.z;
    let a = clamp(0.5 - d / aa, 0.0, 1.0) * (1.0 - 0.75 * gaps);
    let t = clamp(dot(p, s.grad.xy) * s.grad.z + s.grad.w, 0.0, 1.0);
    let wet = 0.86 + 0.24 * fine + 0.10 * smoothstep(side - 5.0, side - 1.0, abs(p.y));
    let fill = mix(s.fill0, s.fill1, t);
    return vec4f(fill.rgb * wet * fill.a, fill.a) * a;
}

@fragment
fn fs(in: Varying) -> @location(0) vec4f {
    let s = shapes[in.id];
    let p = in.local;
    let unit = max(length(vec2f(dpdx(p.x), dpdy(p.x))), 1e-6);
    let surface = vinyl_or_zero(s, p);
    let across = dpdx(p);
    let down = dpdy(p);
    let soft_clip = max(fwidth(in.place), vec2f(1e-4));
    var d = 0.0;
    switch s.kind {
        case 0u: { d = sbox(p, s.half, s.radius); }
        case 1u: {
            let uv = s.atlas.xy + s.atlas.zw * (p / s.half * 0.5 + 0.5);
            d = (0.5 - textureSampleLevel(glyphs, linear_clamp, uv, 0.0).r) * 2.0 * s.pattern.w;
        }
        case 2u: { d = arc(p, s.radius, s.k); }
        case 3u: { d = star(p, s.radius); }
        case 4u: { d = triangle(p, s.half, s.radius); }
        case 10u: { d = splat(p, s.radius, s.k.x); }
        case 12u: { d = corners(p, s.half, s.k); }
        default: { d = length(p) - s.radius; }
    }
    // Splatter is discontinuous between its cells, where a derivative would draw a seam.
    let aa = select(max(fwidth(d), 1e-6), unit, s.kind == 10u);
    var out: vec4f;
    switch s.kind {
        case 5u: {
            let f = max(0.0, 1.0 - length(p) / s.radius);
            out = vec4f(s.fill0.rgb, 1.0) * s.fill0.a * f * f * (3.0 - 2.0 * f);
        }
        case 6u: { out = beam(s, p, unit); }
        case 7u: { out = surface * s.fill0.a; }
        case 8u: { out = metal(s, p, unit); }
        case 11u: { out = record(s, p, unit); }
        case 13u: { out = glass(s, p, unit); }
        case 14u: { out = printed(s, p, across, down, unit); }
        case 15u: { out = sleeve(s, p, unit); }
        case 16u: { out = brush(s, p, unit); }
        case 17u: { out = flame(s, p); }
        default: {
            let t = clamp(dot(p, s.grad.xy) * s.grad.z + s.grad.w, 0.0, 1.0);
            var fill = mix(s.fill0, s.fill1, t);
            if s.pattern.x == 1.0 {
                let w = abs(fract((p.x - p.y) / s.pattern.y) - 0.5) * 2.0;
                let e = fwidth_hint(unit, s.pattern.y);
                fill = vec4f(fill.rgb + s.pattern.z * smoothstep(0.5 - e, 0.5 + e, w), fill.a);
            } else if s.pattern.x == 2.0 {
                let q = (p.x + p.y) / s.pattern.y;
                let weave = 0.5 + 0.5 * sin(q * TAU) * (0.8 + 0.2 * sin((p.x - p.y) / s.pattern.y * 2.1));
                fill = vec4f(fill.rgb + s.pattern.z * (weave - 0.5), fill.a);
            }
            let soft = s.params.z;
            var cover = 0.0;
            if soft > 0.0 { cover = 1.0 - smoothstep(-soft, soft, d); } else { cover = clamp(0.5 - d / aa, 0.0, 1.0); }
            out = vec4f(max(fill.rgb, vec3f(0.0)) * fill.a, fill.a) * cover;
            let w = s.params.x;
            if w > 0.0 {
                let band = clamp(0.5 - (abs(d + w * 0.5) - w * 0.5) / aa, 0.0, 1.0) * s.stroke.a;
                out = over(vec4f(s.stroke.rgb, 1.0) * band, out);
            }
            if s.params.y > 0.0 {
                let f = clamp(1.0 - max(d, 0.0) / s.params.y, 0.0, 1.0);
                out += vec4f(s.glow.rgb * s.glow.a * f * f * (1.0 - cover * fill.a), 0.0);
            }
        }
    }
    let inside = clamp(0.5 + min(in.place - s.clip.xy, s.clip.zw - in.place) / soft_clip, vec2f(0.0), vec2f(1.0));
    out *= in.alpha * inside.x * inside.y;
    out.a *= 1.0 - s.params.w;
    return out;
}

// Derivatives must be taken outside the switch, so the record is evaluated up front.
fn vinyl_or_zero(s: Shape, p: vec2f) -> vec4f {
    if s.kind == 7u { return vinyl(p, s.k.x, s.k.y); }
    return vec4f(0.0);
}

fn fwidth_hint(unit: f32, pitch: f32) -> f32 {
    return clamp(unit / pitch * 2.0, 0.05, 0.5);
}
