// The artwork: a mural, posters and the logo. Painted once and kept as PNG, see `art.rs`. Appended to `ink.wgsl`.

struct Job { which: i32, aa: f32, pad: vec2f }
@group(0) @binding(0) var<uniform> job: Job;

struct Varying { @builtin(position) position: vec4f, @location(0) uv: vec2f }

// Wobble, so ink lines look hand drawn.
fn hand(p: vec2f, amount: f32) -> vec2f {
    return p + amount * (vec2f(inoise(p * 3.1), inoise(p * 3.1 + 19.0)) - 0.5) + amount * 0.25 * (vec2f(inoise(p * 17.0), inoise(p * 17.0 + 5.0)) - 0.5);
}

fn vinyl_art(base: vec4f, p: vec2f, r: f32, label: vec3f, w: f32, aa: f32) -> vec4f {
    let l = length(p);
    var c = lay(base, l - r, vec3f(0.075, 0.060, 0.085), w, aa);
    let a = atan2(p.y, p.x);
    // Two fans of light in bands.
    let fan = max(cos(2.0 * (a + 0.75)), 0.0);
    let rings = step(0.42, fract(l / r * 9.0));
    c = tone(c, l - r * 0.95, vec3f(0.42, 0.37, 0.46), step(0.80, fan) * rings, aa);
    c = tone(c, l - r * 0.95, CREAM, step(0.955, fan) * rings, aa);
    c = tone(c, abs(l - r * 0.94) - w * 0.25, vec3f(0.30, 0.26, 0.33), 1.0, aa);
    c = lay(c, l - r * 0.37, label, w * 0.7, aa);
    c = tone(c, abs(l - r * 0.29) - w * 0.22, INK, 1.0, aa);
    c = lay(c, l - r * 0.05, CREAM, w * 0.6, aa);
    return c;
}

// A boombox. Half its width is 1.
fn boombox(base: vec4f, p0: vec2f, body: vec3f, eyes: vec3f, aa: f32) -> vec4f {
    let p = hand(p0, 0.02);
    var c = base;
    // Aerial and handle.
    c = lay(c, sseg(p, vec2f(0.62, -0.60), vec2f(1.12, -1.28)) - 0.016, CREAM, 0.028, aa);
    c = lay(c, length(p - vec2f(1.12, -1.28)) - 0.045, RED, 0.028, aa);
    let grip = abs(sbox(p - vec2f(0.0, -0.66), vec2f(0.62, 0.22), 0.14)) - 0.045;
    c = lay(c, grip, CREAM, 0.035, aa);
    // Body and its shadow.
    c = lay(c, sbox(p - vec2f(0.055, 0.050), vec2f(1.03, 0.63), 0.09), INK, 0.040, aa);
    let hull = sbox(p, vec2f(1.0, 0.60), 0.08);
    c = lay(c, hull, body, 0.045, aa);
    c = tone(c, max(hull + 0.02, -(p.y - 0.30)), INK, 0.55 * dots(p, 0.045, (p.y - 0.18) * 1.4, aa), aa);
    c = tone(c, max(hull + 0.045, abs(p.y + 0.505) - 0.018), vec3f(1.0), 0.55, aa);
    // Loudspeaker eyes.
    for (var s = -1.0; s <= 1.0; s += 2.0) {
        let e = p - vec2f(s * 0.56, 0.02);
        c = lay(c, length(e) - 0.355, CREAM, 0.038, aa);
        c = lay(c, length(e) - 0.275, eyes, 0.030, aa);
        c = tone(c, length(e) - 0.275, INK, 0.75 * dots(e, 0.034, 1.0 - length(e - vec2f(0.05, 0.09)) * 3.2, aa), aa);
        let look = e - vec2f(-0.055, 0.045);
        c = lay(c, length(look) - 0.125, INK, 0.0, aa);
        c = lay(c, length(look - vec2f(0.045, -0.050)) - 0.036, vec3f(1.0), 0.0, aa);
        // The brow.
        let b = turn(e - vec2f(-s * 0.02, -0.285), s * -0.40);
        c = lay(c, sbox(b, vec2f(0.385, 0.082), 0.02), INK, 0.018, aa);
        c = tone(c, sbox(b - vec2f(0.0, -0.030), vec2f(0.31, 0.012), 0.01), vec3f(0.45), 1.0, aa);
    }
    // The cassette door, as a grin.
    let m = p - vec2f(0.0, 0.33);
    let mouth = max(sbox(m, vec2f(0.215, 0.165), 0.05), -(m.y + 0.13 - 0.35 * m.x * m.x));
    c = lay(c, mouth, INK, 0.030, aa);
    let rows = min(abs(m.y - 0.015) - 0.007, abs(fract(m.x / 0.086) - 0.5) * 0.086 - 0.005);
    c = tone(c, max(mouth + 0.018, -rows), CREAM, 1.0, aa);
    // Keys and dial.
    let k = p - vec2f(0.0, -0.40);
    let key = sbox(vec2f((fract(k.x / 0.092) - 0.5) * 0.092, k.y), vec2f(0.034, 0.045), 0.012);
    c = lay(c, max(key, abs(k.x) - 0.225), CREAM, 0.014, aa);
    c = tone(c, max(sbox(p - vec2f(0.0, -0.20), vec2f(0.17, 0.05), 0.01), -0.0), INK, 1.0, aa);
    c = tone(c, sbox(p - vec2f(0.0, -0.20), vec2f(0.15, 0.033), 0.01), ACID, 1.0, aa);
    c = tone(c, sbox(p - vec2f(0.05, -0.20), vec2f(0.007, 0.033), 0.0), RED, 1.0, aa);
    return c;
}

// An eye whose iris is a record. Half its width is 1.
fn seeing(base: vec4f, p0: vec2f, iris: vec3f, aa: f32) -> vec4f {
    let p = hand(p0, 0.025);
    var c = base;
    let a = atan2(p.x, -p.y);
    // Lashes: tapering strokes around the upper lid.
    for (var i = -3.0; i <= 3.0; i += 1.0) {
        let t = i * 0.33;
        let root = vec2f(sin(t) * 0.86, -cos(t) * 0.60 + 0.08);
        let tip = root + vec2f(sin(t * 1.15), -cos(t * 1.15)) * (0.44 - 0.05 * abs(i));
        c = lay(c, staper(p, root, tip, 0.085, 0.006), INK, 0.012, aa);
    }
    let almond = max(length(p - vec2f(0.0, 0.62)) - 1.18, length(p - vec2f(0.0, -0.62)) - 1.18);
    c = lay(c, almond, CREAM, 0.075, aa);
    let veins = abs(p.y + 0.10 * sin(p.x * 9.0) + 0.05 * sin(p.x * 23.0)) - 0.012;
    c = tone(c, max(almond + 0.03, max(veins, 0.62 - abs(p.x))), RED, 1.0, aa);
    c = tone(c, almond, vec3f(0.62, 0.50, 0.52), 0.9 * dots(p, 0.050, (-p.y - 0.12) * 1.6, aa), aa);
    let inside = cover(almond + 0.012, aa);
    c = mix(c, vinyl_art(c, p, 0.47, iris, 0.030, aa), inside);
    c = tone(c, max(almond, length(p - vec2f(0.17, -0.20)) - 0.085), vec3f(1.0), 1.0, aa);
    c = tone(c, max(almond, length(p - vec2f(0.27, -0.06)) - 0.032), vec3f(1.0), 1.0, aa);
    return c;
}

fn cassette(base: vec4f, p0: vec2f, shell: vec3f, sticker: vec3f, aa: f32) -> vec4f {
    let p = hand(p0, 0.018);
    var c = lay(base, sbox(p - vec2f(0.05, 0.05), vec2f(1.0, 0.64), 0.07), INK, 0.035, aa);
    let hull = sbox(p, vec2f(1.0, 0.64), 0.07);
    c = lay(c, hull, shell, 0.040, aa);
    c = tone(c, hull + 0.03, INK, 0.55 * dots(p, 0.050, (p.x + p.y) * 0.42 - 0.05, aa), aa);
    c = lay(c, sbox(p - vec2f(0.0, -0.13), vec2f(0.86, 0.42), 0.04), sticker, 0.026, aa);
    c = tone(c, sbox(p - vec2f(0.0, 0.17), vec2f(0.86, 0.045), 0.0), RED, 1.0, aa);
    c = tone(c, sbox(p - vec2f(0.0, 0.245), vec2f(0.86, 0.022), 0.0), OCHRE, 1.0, aa);
    // A handwritten label, as a scribble.
    let w = p - vec2f(0.0, -0.39);
    let scrawl = abs(w.y - 0.045 * sin(w.x * 21.0) * (0.6 + 0.4 * sin(w.x * 7.0)) - 0.02 * sin(w.x * 47.0)) - 0.014;
    c = tone(c, max(scrawl, abs(w.x) - 0.62), INK, 1.0, aa);
    c = lay(c, sbox(p - vec2f(0.0, -0.08), vec2f(0.52, 0.185), 0.18), INK, 0.018, aa);
    for (var s = -1.0; s <= 1.0; s += 2.0) {
        let r = p - vec2f(s * 0.32, -0.08);
        let teeth = length(r) - 0.108 + 0.020 * step(0.0, cos(atan2(r.y, r.x) * 6.0));
        c = lay(c, length(r) - 0.145, CREAM, 0.0, aa);
        c = lay(c, teeth, INK, 0.0, aa);
    }
    c = tone(c, sbox(p - vec2f(0.0, -0.08), vec2f(0.115, 0.10), 0.01), vec3f(0.42, 0.20, 0.10), 1.0, aa);
    let foot = max(sbox(p - vec2f(0.0, 0.53), vec2f(0.60, 0.13), 0.0), abs(p.x) - 0.62 + (0.66 - p.y) * 0.30);
    c = lay(c, max(foot, hull + 0.02), shell * 0.72, 0.022, aa);
    for (var i = -1.0; i <= 1.0; i += 1.0) { c = tone(c, length(p - vec2f(i * 0.26, 0.55)) - 0.030, INK, 1.0, aa); }
    return c;
}

// Loose tape: a band along a curve, with a dark and a shiny side.
fn unspooled(base: vec4f, p: vec2f, y: f32, slope: f32, w: f32, light: vec3f, aa: f32) -> vec4f {
    let d = abs(p.y - y) / sqrt(1.0 + slope * slope) - w;
    var c = lay(base, d, light, w * 0.42, aa);
    return tone(c, abs(p.y - y - w * 0.3) / sqrt(1.0 + slope * slope) - w * 0.22, mix(light, INK, 0.45), 1.0, aa);
}

// The DJ controller from above. Half its width is 1.
fn controller(base: vec4f, p0: vec2f, aa: f32) -> vec4f {
    let p = hand(p0, 0.012);
    var c = lay(base, sbox(p - vec2f(0.05, 0.06), vec2f(1.02, 0.64), 0.10), INK, 0.035, aa);
    let hull = sbox(p, vec2f(1.0, 0.62), 0.09);
    c = lay(c, hull, vec3f(0.30, 0.27, 0.33), 0.040, aa);
    c = tone(c, max(hull + 0.035, -(hull + 0.050)), vec3f(0.75, 0.70, 0.76), 1.0, aa);
    c = tone(c, hull + 0.06, INK, 0.5 * dots(p, 0.045, (p.x + p.y) * 0.45, aa), aa);
    let d = p - vec2f(0.34, 0.0);
    c = lay(c, length(d) - 0.545, vec3f(0.60, 0.56, 0.62), 0.030, aa);
    let dot = length(vec2f((fract(atan2(d.y, d.x) * 5.7296) - 0.5) * 0.09, length(d) - 0.518)) - 0.014;
    c = tone(c, dot, ACID, 1.0, aa);
    c = vinyl_art(c, d, 0.480, MAGENTA, 0.022, aa);
    // Three buttons near the edge of the record.
    let hues = array<vec3f, 3>(vec3f(0.10, 0.72, 0.20), vec3f(0.92, 0.13, 0.08), vec3f(0.08, 0.50, 0.95));
    for (var i = 0; i < 3; i++) {
        let b = turn(d, 0.12) - vec2f(-0.365 + 0.018 * abs(f32(i) - 1.0), (f32(i) - 1.0) * 0.205);
        c = lay(c, sbox(b, vec2f(0.078, 0.092), 0.03), CREAM, 0.022, aa);
        c = lay(c, sbox(b, vec2f(0.052, 0.066), 0.02), hues[i], 0.012, aa);
        c = tone(c, sbox(b - vec2f(0.0, -0.040), vec2f(0.034, 0.010), 0.01), vec3f(1.0), 0.8, aa);
    }
    // The mixer: euphoria, dial and crossfader.
    let e = p - vec2f(-0.68, -0.30);
    c = lay(c, length(e) - 0.135, CREAM, 0.024, aa);
    c = lay(c, length(e) - 0.095, vec3f(0.14, 0.30, 0.95), 0.014, aa);
    c = tone(c, sstar(e, 0.075, 5.0, 0.45), vec3f(1.0), 1.0, aa);
    let k = p - vec2f(-0.68, 0.04);
    c = lay(c, length(k) - 0.105, INK, 0.018, aa);
    c = tone(c, length(k) - 0.080, vec3f(0.42, 0.38, 0.45), 1.0, aa);
    c = tone(c, sseg(k, vec2f(0.02, -0.03), vec2f(0.055, -0.075)) - 0.014, ACID, 1.0, aa);
    c = lay(c, sbox(p - vec2f(-0.68, 0.37), vec2f(0.21, 0.022), 0.02), INK, 0.008, aa);
    c = lay(c, sbox(p - vec2f(-0.60, 0.37), vec2f(0.055, 0.095), 0.015), RED, 0.022, aa);
    c = tone(c, sbox(p - vec2f(-0.60, 0.37), vec2f(0.006, 0.090), 0.0), CREAM, 1.0, aa);
    return c;
}

fn mixer(base: vec4f, p0: vec2f, aa: f32) -> vec4f {
    let p = hand(p0, 0.015);
    var c = lay(base, sbox(p - vec2f(0.06, 0.06), vec2f(0.82, 1.04), 0.06), INK, 0.035, aa);
    let hull = sbox(p, vec2f(0.80, 1.02), 0.06);
    c = lay(c, hull, vec3f(0.20, 0.16, 0.24), 0.045, aa);
    c = tone(c, hull + 0.06, INK, 0.6 * dots(p, 0.055, (p.x + p.y) * 0.4, aa), aa);
    // Knobs, each at its own angle.
    for (var i = 0; i < 6; i++) {
        let g = vec2f(f32(i % 3) - 1.0, f32(i / 3));
        let k = p - vec2f(g.x * 0.50, -0.72 + g.y * 0.47);
        let a = -2.2 + 4.4 * ihash(g * 3.7 + 1.9);
        // The scale around it.
        let l = length(k);
        let t = atan2(k.x, -k.y);
        let tick = max(abs(fract(t * 1.9099) - 0.5) - 0.13, max(abs(l - 0.222) - 0.018, abs(t) - 2.4));
        c = tone(c, tick * 0.4, CREAM, 1.0, aa);
        c = lay(c, l - 0.165, array<vec3f, 3>(RED, ACID, MAGENTA)[(i + i / 3) % 3], 0.028, aa);
        c = tone(c, max(l - 0.165, -(length(k - vec2f(-0.03, -0.035)) - 0.158)), INK, 0.45, aa);
        c = lay(c, sseg(k, vec2f(0.0), vec2f(sin(a), -cos(a)) * 0.13) - 0.018, vec3f(1.0), 0.012, aa);
    }
    // Faders.
    for (var i = 0; i < 3; i++) {
        let x = (f32(i) - 1.0) * 0.50;
        c = tone(c, sbox(p - vec2f(x, 0.36), vec2f(0.026, 0.33), 0.02), INK, 1.0, aa);
        let marks = max(abs(fract((p.y - 0.03) / 0.082) - 0.5) * 0.082 - 0.006, max(abs(abs(p.x - x) - 0.11) - 0.035, abs(p.y - 0.36) - 0.31));
        c = tone(c, marks, CREAM, 0.8, aa);
        let y = 0.16 + 0.40 * ihash(vec2f(f32(i), 8.3));
        c = lay(c, sbox(p - vec2f(x, y), vec2f(0.115, 0.062), 0.015), CREAM, 0.028, aa);
        c = tone(c, sbox(p - vec2f(x, y), vec2f(0.110, 0.012), 0.0), RED, 1.0, aa);
    }
    c = tone(c, sbox(p - vec2f(0.0, 0.86), vec2f(0.52, 0.024), 0.02), INK, 1.0, aa);
    c = lay(c, sbox(p - vec2f(0.22, 0.86), vec2f(0.062, 0.105), 0.015), ACID, 0.028, aa);
    c = tone(c, sbox(p - vec2f(0.22, 0.86), vec2f(0.010, 0.100), 0.0), INK, 1.0, aa);
    return c;
}

// A plug pulled out of its socket.
fn unplugged(base: vec4f, p0: vec2f, aa: f32) -> vec4f {
    let p = hand(p0, 0.015);
    var c = base;
    let burst = sstar(turn(p - vec2f(0.42, -0.66), 0.2), 0.52, 11.0, 0.52);
    c = lay(c, burst, ACID, 0.040, aa);
    c = lay(c, sstar(turn(p - vec2f(0.42, -0.66), 0.45), 0.29, 9.0, 0.55), vec3f(1.0), 0.0, aa);
    // The cable leaves at the bottom.
    let x = -0.55 + 0.34 * sin((p.y - 0.55) * 3.1) * smoothstep(0.35, 0.8, p.y);
    c = lay(c, max(abs(p.x - x) - 0.066, 0.45 - p.y), MAGENTA, 0.040, aa);
    c = tone(c, max(abs(p.x - x + 0.022) - 0.012, 0.45 - p.y), vec3f(1.0), 0.65, aa);
    let q = turn(p - vec2f(-0.20, 0.02), 0.66);
    c = lay(c, sbox(q - vec2f(0.0, 0.42), vec2f(0.075, 0.18), 0.05), INK, 0.026, aa);
    c = lay(c, sbox(q - vec2f(0.0, 0.10), vec2f(0.150, 0.24), 0.045), RED, 0.036, aa);
    let ridge = max(abs(fract(q.y / 0.062) - 0.5) * 0.062 - 0.012, sbox(q - vec2f(0.0, 0.15), vec2f(0.150, 0.13), 0.0));
    c = tone(c, ridge, INK, 0.75, aa);
    c = tone(c, sbox(q - vec2f(-0.085, 0.08), vec2f(0.018, 0.17), 0.018), vec3f(1.0), 0.75, aa);
    c = lay(c, sbox(q - vec2f(0.0, -0.32), vec2f(0.062, 0.20), 0.0), OCHRE, 0.032, aa);
    c = tone(c, abs(q.y + 0.40) - 0.016 + step(0.062, abs(q.x)), INK, 1.0, aa);
    let tip = min(length((q - vec2f(0.0, -0.575)) * vec2f(1.0, 0.75)) - 0.072, sbox(q - vec2f(0.0, -0.53), vec2f(0.040, 0.05), 0.0));
    c = lay(c, tip, OCHRE, 0.032, aa);
    c = tone(c, sbox(q - vec2f(-0.024, -0.33), vec2f(0.010, 0.17), 0.01), vec3f(1.0), 0.8, aa);
    return c;
}

fn microphone(base: vec4f, p0: vec2f, aa: f32) -> vec4f {
    let p = turn(hand(p0, 0.015), 0.42);
    var c = base;
    let grip = max(abs(p.x) - mix(0.235, 0.135, clamp((p.y - 0.05) / 1.0, 0.0, 1.0)), max(-p.y + 0.02, p.y - 1.16));
    c = lay(c, grip - 0.01, vec3f(0.17, 0.13, 0.21), 0.042, aa);
    c = tone(c, max(grip, abs(p.x + 0.075) - 0.022), vec3f(0.60, 0.55, 0.66), 1.0, aa);
    c = lay(c, sbox(p - vec2f(0.02, 0.42), vec2f(0.045, 0.085), 0.02), RED, 0.020, aa);
    c = lay(c, sbox(p, vec2f(0.275, 0.055), 0.02), OCHRE, 0.036, aa);
    let ball = length((p - vec2f(0.0, -0.36)) * vec2f(1.0, 0.94)) - 0.375;
    c = lay(c, ball, vec3f(0.72, 0.68, 0.74), 0.045, aa);
    let q = p - vec2f(0.0, -0.36);
    let bulge = q / max(sqrt(max(0.22 - dot(q, q), 0.012)), 0.05);
    let mesh = min(abs(fract((bulge.x + bulge.y) * 2.6) - 0.5), abs(fract((bulge.x - bulge.y) * 2.6) - 0.5));
    c = tone(c, ball + 0.02, INK, 1.0 - smoothstep(0.10, 0.16, mesh), aa);
    c = tone(c, ball, INK, 0.8 * dots(p, 0.050, (q.x + q.y) * 0.9, aa), aa);
    c = tone(c, max(ball + 0.05, length(q - vec2f(-0.13, -0.15)) - 0.085), vec3f(1.0), 0.9, aa);
    return c;
}

fn rays(p: vec2f, count: f32, spin: f32) -> f32 {
    return step(0.0, sin(atan2(p.y, p.x) * count + spin));
}

// Splashes of a color, with loose drops.
fn spatter(under: vec4f, p: vec2f, cell: f32, amount: f32, color: vec3f, seed: f32, aa: f32) -> vec4f {
    let q = p / cell;
    let i = floor(q);
    var d = 1e3;
    for (var y = -1.0; y <= 1.0; y += 1.0) {
        for (var x = -1.0; x <= 1.0; x += 1.0) {
            let c = i + vec2f(x, y);
            let h = ihash(c + seed);
            if h > amount { continue; }
            let at = c + 0.5 + 0.7 * (vec2f(ihash(c + seed + 3.1), ihash(c + seed + 8.7)) - 0.5);
            let s = ihash(c + seed + 5.5);
            // Mostly fine drops, and a few larger ones.
            let v = q - at;
            d = min(d, length(v * vec2f(1.0, 0.9)) - 0.012 - 0.03 * s * s);
            let a = atan2(v.y, v.x);
            d = min(d, length(v) - 0.13 * s * s * s * s * s * (1.0 + 0.22 * sin(a * 5.0 + 40.0 * s) + 0.16 * sin(a * 9.0 + 70.0 * s)));
        }
    }
    return tone(under, d * cell, color, 1.0, aa);
}

fn paper(c: vec4f, p: vec2f, seed: f32) -> vec4f {
    let grain = 0.93 + 0.10 * inoise(p * 190.0) + 0.05 * ifbm(p * 9.0 + seed);
    // Creases from folding, and patches without ink.
    let crease = min(abs(p.x + 0.02 * sin(p.y * 5.0) - 0.03 + 0.1 * seed % 0.13), abs(p.y - 0.05 + 0.015 * sin(p.x * 7.0)));
    let worn = smoothstep(0.012, 0.0, crease) * smoothstep(0.35, 0.75, inoise(p * 13.0 + seed)) * 0.55 + smoothstep(0.66, 0.74, ifbm(turn(p, 0.7) * 24.0 + seed * 3.0)) * smoothstep(0.48, 0.62, ifbm(p * 3.0 + seed)) * 0.55;
    return vec4f(mix(c.rgb, vec3f(0.84, 0.77, 0.68), worn) * grain, c.a);
}

// Backs of the posters. The picture is 2 wide and 2.8 tall.
fn back(i: i32, p: vec2f, aa: f32) -> vec4f {
    var c = vec4f(PURPLE, 1.0);
    let l = length(p - vec2f(0.0, -0.25));
    switch i {
        case 0: {
            c = vec4f(mix(MAGENTA, PURPLE, rays(p - vec2f(0.0, -0.25), 11.0, 0.4)), 1.0);
            c = tone(c, -1.0, INK, 0.85 * dots(p, 0.075, l * 0.55 - 0.28, aa), aa);
            c = lay(c, abs(l - 0.98) - 0.055, ACID, 0.030, aa);
        }
        case 1: {
            c = vec4f(OCHRE, 1.0);
            let s = fract((p.x * 0.6 + p.y) * 1.35 + 0.10 * sin(p.x * 3.0));
            c = tone(c, abs(s - 0.5) * 0.7 - 0.16, ORANGE, 1.0, aa);
            c = tone(c, -1.0, RED, 0.9 * dots(p, 0.085, p.y * 0.42 + 0.02, aa), aa);
        }
        case 2: {
            c = vec4f(mix(RED, DEEP, step(0.5, fract(l * 2.6))), 1.0);
            c = tone(c, -1.0, INK, 0.9 * dots(p, 0.080, l * 0.6 - 0.35, aa), aa);
        }
        case 3: {
            c = vec4f(TEAL, 1.0);
            let g = abs(fract(p * 2.6) - 0.5);
            c = tone(c, 0.07 - (0.5 - max(g.x, g.y)) * 2.0, vec3f(0.03, 0.30, 0.33), 1.0, aa * 3.0);
            c = tone(c, -1.0, INK, 0.9 * dots(p, 0.080, abs(p.x) * 0.45 + p.y * 0.18 - 0.15, aa), aa);
        }
        case 4: {
            c = vec4f(mix(CREAM, vec3f(0.90, 0.72, 0.42), rays(p - vec2f(0.1, -0.3), 13.0, 1.1)), 1.0);
            c = lay(c, length(p - vec2f(0.12, -0.42)) - 0.80, RED, 0.040, aa);
            c = tone(c, length(p - vec2f(0.12, -0.42)) - 0.80, DEEP, dots(p, 0.075, (p.y + 0.55) * 0.6, aa), aa);
        }
        default: {
            c = vec4f(vec3f(0.20, 0.17, 0.23), 1.0);
            let s = step(0.5, fract((p.x - p.y) * 1.25));
            c = tone(c, max(-1.0, abs(p.y - 0.62) - 0.12), mix(ACID, INK, s), 1.0, aa);
            c = tone(c, -1.0, INK, 0.9 * dots(p, 0.085, l * 0.4 - 0.1, aa), aa);
        }
    }
    c = spatter(c, p, 0.36, 0.22, CREAM, f32(i) * 7.0, aa);
    c = spatter(c, p, 0.22, 0.20, INK, f32(i) * 5.0 + 2.0, aa);
    // The lower end of a poster is dark, for its name.
    let edge = 0.80 + 0.07 * inoise(vec2f(p.x * 5.0, f32(i))) + 0.03 * inoise(vec2f(p.x * 21.0, f32(i)));
    c = tone(c, max(edge - p.y, -runs(p, edge, 0.15, 0.24, 0.020)), INK, 1.0, aa);
    let rim = sbox(p, vec2f(0.935, 1.335), 0.0);
    c = tone(c, -rim, CREAM, 1.0, aa * 2.0);
    return paper(c, p, f32(i) * 1.7);
}

fn front(i: i32, p: vec2f, aa: f32) -> vec4f {
    let none = vec4f(0.0);
    switch i {
        case 0: {
            var c = lay(none, sbolt(turn(p - vec2f(-0.66, -0.98), -0.25), 0.34), ACID, 0.040, aa);
            c = lay(c, sbolt(turn(p - vec2f(0.72, 0.44), -0.25), 0.27), ACID, 0.036, aa);
            c = seeing(c, (p - vec2f(0.0, -0.22)) / 0.84, RED, aa / 0.84);
            return lay(c, scrown(turn(p - vec2f(0.42, -1.02), 0.24), 0.19), ACID, 0.032, aa);
        }
        case 1: {
            let a = p.y;
            var c = none;
            let y1 = 0.34 + 0.20 * sin(p.x * 5.2 + 0.6);
            c = unspooled(c, p, y1, 1.04 * cos(p.x * 5.2 + 0.6), 0.050, vec3f(0.50, 0.24, 0.12), aa);
            let y2 = 0.46 + 0.16 * sin(p.x * 7.4 - 1.0);
            c = unspooled(c, p, y2, 1.18 * cos(p.x * 7.4 - 1.0), 0.042, vec3f(0.62, 0.31, 0.15), aa);
            c = cassette(c, turn(p - vec2f(0.0, -0.40), 0.20) / 0.80, vec3f(0.22, 0.18, 0.27), CREAM, aa / 0.80);
            return lay(c, sarrow(p, vec2f(-0.80, -1.18), vec2f(-0.28, -0.98), 0.055), MAGENTA, 0.034, aa);
        }
        case 2: {
            var c = controller(none, turn(p - vec2f(0.0, -0.22), -0.17) / 0.90, aa / 0.90);
            c = lay(c, sstar(turn(p - vec2f(0.64, -1.02), 0.3), 0.20, 5.0, 0.42), ACID, 0.034, aa);
            return lay(c, sstar(turn(p - vec2f(-0.72, 0.46), 0.1), 0.13, 5.0, 0.42), CREAM, 0.030, aa);
        }
        case 3: { return mixer(none, turn(p - vec2f(0.0, -0.26), 0.13) / 0.86, aa / 0.86); }
        case 4: {
            var c = microphone(none, (p - vec2f(0.08, -0.32)) / 0.98, aa / 0.98);
            c = lay(c, scrown(turn(p - vec2f(0.34, -1.04), 0.40), 0.235), ACID, 0.036, aa);
            return lay(c, sbolt(turn(p - vec2f(-0.62, -0.28), 0.5), 0.24), MAGENTA, 0.036, aa);
        }
        default: { return unplugged(none, (p - vec2f(0.02, -0.20)) / 0.94, aa / 0.94); }
    }
}

// Letters of the logo, as polygons. Points in a box of 100, y down.
const D = array<vec2f, 10>(vec2f(2.0, 5.0), vec2f(50.0, -3.0), vec2f(82.0, 13.0), vec2f(93.0, 45.0), vec2f(84.0, 80.0), vec2f(54.0, 103.0), vec2f(-4.0, 97.0), vec2f(8.0, 72.0), vec2f(4.0, 42.0), vec2f(11.0, 28.0));
const J = array<vec2f, 12>(vec2f(26.0, 3.0), vec2f(97.0, -4.0), vec2f(91.0, 27.0), vec2f(80.0, 28.0), vec2f(83.0, 70.0), vec2f(64.0, 100.0), vec2f(20.0, 105.0), vec2f(-5.0, 82.0), vec2f(4.0, 56.0), vec2f(34.0, 63.0), vec2f(45.0, 60.0), vec2f(41.0, 31.0));
const C = array<vec2f, 14>(vec2f(88.0, 4.0), vec2f(95.0, 36.0), vec2f(62.0, 38.0), vec2f(52.0, 34.0), vec2f(42.0, 42.0), vec2f(41.0, 60.0), vec2f(53.0, 69.0), vec2f(68.0, 62.0), vec2f(97.0, 60.0), vec2f(90.0, 94.0), vec2f(56.0, 105.0), vec2f(15.0, 97.0), vec2f(-3.0, 60.0), vec2f(12.0, 12.0));
const L = array<vec2f, 10>(vec2f(0.0, 4.0), vec2f(42.0, -3.0), vec2f(38.0, 34.0), vec2f(43.0, 63.0), vec2f(58.0, 67.0), vec2f(92.0, 57.0), vec2f(97.0, 96.0), vec2f(48.0, 104.0), vec2f(-4.0, 98.0), vec2f(8.0, 52.0));
const N = array<vec2f, 12>(vec2f(-2.0, 6.0), vec2f(34.0, -2.0), vec2f(60.0, 40.0), vec2f(57.0, 3.0), vec2f(94.0, -3.0), vec2f(90.0, 46.0), vec2f(99.0, 98.0), vec2f(63.0, 104.0), vec2f(37.0, 62.0), vec2f(41.0, 99.0), vec2f(0.0, 103.0), vec2f(9.0, 54.0));
const E = array<vec2f, 14>(vec2f(3.0, 5.0), vec2f(88.0, -4.0), vec2f(94.0, 27.0), vec2f(46.0, 31.0), vec2f(45.0, 39.0), vec2f(80.0, 36.0), vec2f(82.0, 62.0), vec2f(45.0, 63.0), vec2f(47.0, 70.0), vec2f(96.0, 65.0), vec2f(95.0, 98.0), vec2f(5.0, 105.0), vec2f(10.0, 74.0), vec2f(-3.0, 40.0));

struct Edge { d: f32, s: f32 }
fn edge(was: Edge, p: vec2f, a: vec2f, b: vec2f) -> Edge {
    let e = b - a;
    let w = p - a;
    let q = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
    let c = vec3<bool>((p.y >= a.y), (p.y < b.y), (e.x * w.y > e.y * w.x));
    let flip = all(c) || !any(c);
    return Edge(min(was.d, dot(q, q)), select(was.s, -was.s, flip));
}

fn letter(which: i32, p: vec2f) -> f32 {
    var e = Edge(1e9, 1.0);
    var hole = 1e3;
    switch which {
        case 0: { for (var i = 0; i < 10; i++) { e = edge(e, p, D[i], D[(i + 1) % 10]); } hole = sseg(p, vec2f(45.0, 35.0), vec2f(47.0, 66.0)) - 6.0; }
        case 1: { for (var i = 0; i < 12; i++) { e = edge(e, p, J[i], J[(i + 1) % 12]); } }
        case 2: { for (var i = 0; i < 14; i++) { e = edge(e, p, C[i], C[(i + 1) % 14]); } }
        case 3: { for (var i = 0; i < 10; i++) { e = edge(e, p, L[i], L[(i + 1) % 10]); } }
        case 5: { for (var i = 0; i < 12; i++) { e = edge(e, p, N[i], N[(i + 1) % 12]); } }
        default: { for (var i = 0; i < 14; i++) { e = edge(e, p, E[i], E[(i + 1) % 14]); } }
    }
    return max(e.s * sqrt(e.d), -hole) - 3.0;
}

// Where a letter stands: center, width, height, lean.
const PLACES = array<vec4f, 7>(vec4f(-0.62, -0.42, 0.62, 0.66), vec4f(-0.02, -0.48, 0.60, 0.72), vec4f(-1.36, 0.36, 0.60, 0.70), vec4f(-0.82, 0.40, 0.50, 0.72), vec4f(-0.22, 0.36, 0.64, 0.64), vec4f(0.44, 0.38, 0.64, 0.74), vec4f(1.08, 0.34, 0.62, 0.78));
const LEANS = array<f32, 7>(-0.13, 0.05, -0.08, 0.05, 0.0, -0.05, 0.09);

fn name_letter(i: i32, p: vec2f) -> f32 {
    let at = PLACES[i];
    let q = turn(p - at.xy, LEANS[i]);
    if i == 4 { return length(q) - at.z * 0.5; }
    return letter(i, q / at.zw * 100.0 + 50.0) * 0.01 * min(at.z, at.w);
}

// 4 wide and 2 tall.
fn logo(p0: vec2f, aa: f32) -> vec4f {
    let p = hand(p0 * 1.10, 0.012);
    var all_letters = 1e3;
    for (var i = 0; i < 7; i++) { all_letters = min(all_letters, name_letter(i, p)); }
    let arrow = sarrow(p, vec2f(1.24, 0.12), vec2f(1.80, -0.34), 0.085);
    let tail = sarrow(p, vec2f(-1.52, 0.52), vec2f(-1.86, 0.82), 0.070);
    let crown = scrown(turn(p - vec2f(-0.86, -0.80), -0.24), 0.155);
    var solid = min(min(all_letters, crown), min(arrow, tail));
    // Paint runs from the lower edge.
    let drops = array<vec3f, 7>(vec3f(-1.18, 0.86, 0.020), vec3f(-1.06, 0.79, 0.014), vec3f(-0.62, 0.90, 0.022), vec3f(-0.18, 0.84, 0.017), vec3f(0.36, 0.92, 0.021), vec3f(0.50, 0.82, 0.014), vec3f(1.02, 0.87, 0.019));
    for (var i = 0; i < 7; i++) {
        let e = drops[i];
        solid = min(solid, min(sseg(p, vec2f(e.x, 0.62), vec2f(e.x, e.y)) - e.z * 0.8, length(p - vec2f(e.x, e.y)) - e.z * 1.5));
    }
    var c = vec4f(0.0);
    c = mix(c, vec4f(INK, 1.0), cover(solid - 0.105, aa));
    c = mix(c, vec4f(CREAM, 1.0), cover(solid - 0.082, aa));
    c = mix(c, vec4f(MAGENTA, 1.0), cover(solid - 0.046, aa));
    c = lay(c, crown, ACID, 0.022, aa);
    c = lay(c, min(arrow, tail), ORANGE, 0.026, aa);
    // Later letters lie on top of earlier ones.
    let order = array<i32, 7>(1, 0, 2, 4, 3, 6, 5);
    for (var k = 0; k < 7; k++) {
        let i = order[k];
        let d = name_letter(i, p);
        let at = PLACES[i];
        let y = clamp((p.y - at.y) / at.w + 0.5, 0.0, 1.0);
        if i == 4 {
            c = vinyl_art(lay(c, d, INK, 0.026, aa), p - at.xy, at.z * 0.5, RED, 0.018, aa);
            continue;
        }
        var fill = select(mix(ACID, OCHRE, smoothstep(0.15, 0.8, y)), mix(vec3f(1.0), CREAM, y), i < 2);
        c = lay(c, d, fill, 0.026, aa);
        let low = select(ORANGE, OCHRE, i < 2);
        c = tone(c, d, low, dots(p, 0.034, (y - 0.36) * 1.25, aa), aa);
        // Bevel: light along the upper left, dark along the lower right.
        let e = 0.012;
        let slope = normalize(vec2f(name_letter(i, p + vec2f(e, 0.0)) - d, name_letter(i, p + vec2f(0.0, e)) - d) + 1e-5);
        let rim = max(d, -d - 0.030);
        c = tone(c, max(rim, dot(slope, vec2f(0.6, 0.8)) + 0.25), vec3f(1.0), 0.85, aa);
        c = tone(c, max(rim, 0.35 - dot(slope, vec2f(0.6, 0.8))), select(RED, ORANGE, i < 2), 0.85, aa);
        // Highlight.
        let s = turn(p - at.xy + vec2f(at.z * 0.24, at.w * 0.26), 0.3);
        c = tone(c, max(d + 0.045, sbox(s, vec2f(0.012, 0.075), 0.012)), vec3f(1.0), 1.0, aa);
    }
    return vec4f(c.rgb * (0.95 + 0.08 * inoise(p * 80.0)) * c.a, c.a);
}

fn building(c: vec4f, p: vec2f, x: f32, w: f32, top: f32, color: vec3f, seed: f32, aa: f32) -> vec4f {
    let d = max(abs(p.x - x) - w, top - p.y);
    var o = lay(c, d, color, 0.035, aa);
    let g = (p - vec2f(x, top)) / vec2f(0.17, 0.23);
    let cell = floor(g);
    let f = abs(fract(g) - 0.5);
    let lit = step(0.55, ihash(cell + seed));
    return tone(o, max(max(max(f.x - 0.27, f.y - 0.30) * 0.2, d + 0.07), 0.12 - (p.y - top)), mix(INK, OCHRE, lit), 1.0, aa);
}

fn watertower(c: vec4f, p: vec2f, s: f32, aa: f32) -> vec4f {
    let q = p / s;
    var o = c;
    for (var i = -1.0; i <= 1.0; i += 1.0) { o = lay(o, (sseg(q, vec2f(i * 0.34, 0.4), vec2f(i * 0.48, 1.6)) - 0.03) * s, INK, 0.0, aa); }
    o = lay(o, (abs(q.y - 1.0) - 0.025 + step(0.44, abs(q.x))) * s, INK, 0.0, aa);
    o = lay(o, max(abs(q.x) - 0.52, abs(q.y) - 0.42) * s, vec3f(0.36, 0.11, 0.12), 0.03, aa);
    o = tone(o, max(abs(fract(q.x * 6.0) - 0.5) - 0.06, max(abs(q.x) - 0.5, abs(q.y) - 0.4)) * s * 0.3, INK, 0.8, aa);
    return lay(o, stri(q, vec2f(-0.64, -0.40), vec2f(0.0, -0.86), vec2f(0.64, -0.40)) * s, INK, 0.02, aa);
}

// The wall: 18 wide and 6.75 tall, with x to the right from its middle and y down from its top.
fn mural(p0: vec2f, aa: f32) -> vec4f {
    let p = hand(p0, 0.05);
    // Rays from behind the houses.
    let sun = p - vec2f(-1.7, 4.4);
    let r = rays(sun, 17.0, 0.6);
    var c = vec4f(mix(vec3f(0.60, 0.075, 0.060), DEEP, r), 1.0);
    // Colors along the wall: purple, red, ochre.
    let along = p.x + 0.7 * sin(p.y * 1.3) + 0.5 * (ifbm(p * 0.8) - 0.5);
    let left = mix(PURPLE * 0.75, MAGENTA * 0.55, r);
    let right = mix(vec3f(0.80, 0.38, 0.045), OCHRE * 0.95, r);
    c = tone(c, -1.0, left, dots(p, 0.12, (-along - 3.2) * 0.75, aa), aa);
    c = vec4f(mix(c.rgb, left, smoothstep(-5.0, -6.2, along)), 1.0);
    c = tone(c, -1.0, right, dots(p, 0.12, (along - 2.2) * 0.75, aa), aa);
    c = vec4f(mix(c.rgb, right, smoothstep(3.6, 4.8, along)), 1.0);
    c = lay(c, length(sun) - 1.75, OCHRE, 0.07, aa);
    c = tone(c, length(sun) - 1.75, ORANGE, dots(p, 0.10, (p.y - 3.0) * 0.75, aa), aa);
    // The city.
    c = building(c, p, -8.3, 0.7, 3.5, vec3f(0.17, 0.05, 0.24), 1.0, aa);
    c = building(c, p, -6.9, 0.55, 2.9, vec3f(0.21, 0.06, 0.29), 2.0, aa);
    c = building(c, p, -3.6, 0.5, 3.2, vec3f(0.30, 0.05, 0.13), 3.0, aa);
    c = watertower(c, p - vec2f(-2.55, 2.55), 0.72, aa);
    c = building(c, p, -2.5, 0.62, 3.65, vec3f(0.24, 0.04, 0.12), 4.0, aa);
    c = building(c, p, -1.2, 0.55, 3.0, vec3f(0.33, 0.06, 0.09), 5.0, aa);
    c = building(c, p, 0.1, 0.65, 3.85, vec3f(0.26, 0.04, 0.10), 6.0, aa);
    c = building(c, p, 2.4, 0.6, 3.1, vec3f(0.35, 0.08, 0.06), 7.0, aa);
    c = building(c, p, 6.6, 0.55, 2.9, vec3f(0.42, 0.13, 0.04), 8.0, aa);
    c = building(c, p, 8.2, 0.75, 3.5, vec3f(0.36, 0.10, 0.04), 9.0, aa);
    // Tape along the whole wall, behind the figures and in front of the city.
    let s = p.x * 0.95;
    let w = 0.18 + 0.07 * sin(p.x * 0.8 + 1.0);
    let y1 = 4.35 + 0.72 * sin(s + 0.4) + 0.12 * sin(s * 1.7);
    let m1 = 0.95 * (0.72 * cos(s + 0.4) + 0.204 * cos(s * 1.7));
    c = unspooled(c, p, y1, m1, w, CREAM, aa);
    let y2 = 4.75 + 0.62 * sin(s * 1.2 + 2.6);
    c = unspooled(c, p, y2, 0.95 * 0.744 * cos(s * 1.2 + 2.6), w * 0.8, MAGENTA, aa);
    // The eye on the left.
    c = seeing(c, turn(p - vec2f(-5.75, 2.55), 0.10) / 1.85, MAGENTA, aa / 1.85);
    c = tone(c, max(runs(p - vec2f(-5.75, 0.0), 3.55, 0.34, 1.6, 0.045), max(abs(p.x + 5.75) - 1.3, 3.55 - p.y)), INK, 1.0, aa);
    // The boombox on the right.
    c = boombox(c, turn(p - vec2f(5.35, 3.35), -0.09) / 2.05, RED, OCHRE, aa / 2.05);
    c = lay(c, scrown(turn(p - vec2f(4.15, 0.98), -0.22), 0.55), ACID, 0.075, aa);
    c = lay(c, sbolt(turn(p - vec2f(8.05, 1.55), 0.3), 0.95), ACID, 0.075, aa);
    c = lay(c, sbolt(turn(p - vec2f(2.45, 1.85), -0.35), 0.75), MAGENTA, 0.070, aa);
    c = lay(c, sstar(turn(p - vec2f(-3.25, 1.05), 0.25), 0.46, 5.0, 0.42), CREAM, 0.065, aa);
    c = lay(c, sstar(turn(p - vec2f(-8.25, 1.0), -0.2), 0.40, 5.0, 0.42), ACID, 0.060, aa);
    c = lay(c, sarrow(p, vec2f(-1.55, 1.75), vec2f(0.15, 0.85), 0.13), ORANGE, 0.065, aa);
    c = vinyl_art(c, p - vec2f(1.35, 5.35), 1.10, RED, 0.060, aa);
    // The lower edge is rolled over with dark paint, with tags on it.
    let roll = 5.95 + 0.10 * inoise(vec2f(p.x * 2.0, 1.0)) + 0.08 * inoise(vec2f(p.x * 11.0, 4.0));
    c = tone(c, roll - p.y, vec3f(0.10, 0.075, 0.11), 1.0, aa);
    let tag_x = p.x * 1.7;
    let tag = 6.33 + 0.13 * sin(tag_x * 5.3) * sin(tag_x * 1.9 + 1.0) + 0.05 * sin(tag_x * 13.0);
    let wrote = step(0.45, inoise(vec2f(floor(tag_x / 2.6), 3.0)));
    c = tone(c, abs(p.y - tag) * 0.55 - 0.020 + (1.0 - wrote), mix(ACID, MAGENTA, step(0.5, ihash(vec2f(floor(tag_x / 2.6), 8.0)))), 0.9, aa);
    c = spatter(c, p, 0.9, 0.30, CREAM, 3.0, aa);
    c = spatter(c, p, 0.6, 0.24, INK, 11.0, aa);
    c = spatter(c, p, 1.1, 0.16, MAGENTA, 23.0, aa);
    return vec4f(c.rgb * (0.86 + 0.26 * ifbm(p * 2.4)), 1.0);
}

@fragment
fn paint(in: Varying) -> @location(0) vec4f {
    if job.which == 100 { return mural((in.uv - vec2f(0.5, 0.0)) * vec2f(18.0, 6.75), job.aa); }
    if job.which == 101 { return logo((in.uv - 0.5) * vec2f(4.0, 2.0), job.aa); }
    let p = (in.uv - 0.5) * vec2f(2.0, 2.8);
    if job.which < 6 { return back(job.which, p, job.aa); }
    let c = front(job.which - 6, p, job.aa);
    return vec4f(c.rgb * c.a, c.a);
}
