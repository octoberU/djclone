// Bloom and final output.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var bloom: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn fullscreen(@builtin(vertex_index) i: u32) -> Varying {
    let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return Varying(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

fn tap(uv: vec2f) -> vec3f {
    return textureSampleLevel(source, linear_clamp, uv, 0.0).rgb;
}

fn box4(uv: vec2f, o: vec2f) -> vec3f {
    return (tap(uv + o * vec2f(-1.0, -1.0)) + tap(uv + o * vec2f(1.0, -1.0)) + tap(uv + o * vec2f(-1.0, 1.0)) + tap(uv + o)) * 0.25;
}

// Keeps only what is about as bright as the display can show, or brighter.
@fragment
fn bright(in: Varying) -> @location(0) vec4f {
    let c = min(box4(in.uv, 1.0 / vec2f(textureDimensions(source))), vec3f(8.0));
    let peak = max(c.r, max(c.g, c.b));
    return vec4f(c * smoothstep(0.75, 1.3, peak), 1.0);
}

@fragment
fn down(in: Varying) -> @location(0) vec4f {
    let o = 1.0 / vec2f(textureDimensions(source));
    return vec4f(box4(in.uv, o * 0.5) * 0.5 + box4(in.uv, o * 1.5) * 0.5, 1.0);
}

@fragment
fn up(in: Varying) -> @location(0) vec4f {
    let o = 1.0 / vec2f(textureDimensions(source));
    return vec4f(tap(in.uv) * 0.25 + box4(in.uv, o) * 0.75, 1.0);
}

fn finished(uv: vec2f) -> vec3f {
    return textureSampleLevel(source, linear_clamp, uv, 0.0).rgb + textureSampleLevel(bloom, linear_clamp, uv, 0.0).rgb * 0.16;
}

@fragment
fn keep(in: Varying) -> @location(0) vec4f {
    return vec4f(finished(in.uv), 1.0);
}

@fragment
fn present(in: Varying) -> @location(0) vec4f {
    let c = finished(in.uv);
    // Dither by half a step of 8 bits, against banding in dark gradients.
    let n = fract(52.9829189 * fract(dot(in.position.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    return vec4f(c + n / 255.0, 1.0);
}
