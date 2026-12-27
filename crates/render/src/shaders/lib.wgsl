// What all shaders share. Colours are gamma encoded and, unless said otherwise, already multiplied
// by their alpha. Texel positions: 0.5 is the middle of the first texel.
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var t0: texture_2d<f32>;
@group(0) @binding(3) var t1: texture_2d<f32>;
@group(0) @binding(4) var t2: texture_2d<f32>;

const LUMA = vec3f(0.2126, 0.7152, 0.0722);
const PI = 3.14159265;

fn luma(c: vec3f) -> f32 {
    return dot(c, LUMA);
}

// Only `size` texels of the texture are in use; outside of them its edge goes on.
fn tap(t: texture_2d<f32>, x: vec2f, size: vec2f) -> vec4f {
    return textureSampleLevel(t, smp, clamp(x, vec2f(0.5), size - 0.5) / vec2f(textureDimensions(t)), 0.0);
}

fn cubic(v: f32) -> f32 {
    let x = abs(v);
    if x >= 2.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return ((2.5 - 0.5 * x) * x - 4.0) * x + 2.0;
    }
    return (1.5 * x - 2.5) * x * x + 1.0;
}

// Bicubic (Catmull-Rom), sharp both ways: s = texels in a pixel of the result, at least 1. When
// making something smaller the kernel grows with s, so nothing flickers or gets jagged.
fn resample(t: texture_2d<f32>, x: vec2f, size: vec2f, s: vec2f) -> vec4f {
    var sum = vec4f(0.0);
    var all = 0.0;
    let first = floor(x - 2.0 * s - 0.5) + 1.0;
    if max(s.x, s.y) < 2.0 {
        let n = vec2i(ceil(4.0 * s));
        let last = vec2i(size) - 1;
        for (var j = 0; j < n.y; j++) {
            let y = first.y + f32(j);
            let wy = cubic((y + 0.5 - x.y) / s.y);
            for (var i = 0; i < n.x; i++) {
                let q = first.x + f32(i);
                let w = wy * cubic((q + 0.5 - x.x) / s.x);
                sum += w * textureLoad(t, clamp(vec2i(vec2f(q, y)), vec2i(0), last), 0);
                all += w;
            }
        }
        return sum / all;
    }
    // much smaller: two texels at a time with the sampler's own interpolation
    let n = min(vec2i(2.0 * s) + 1, vec2i(48));
    for (var j = 0; j < n.y; j++) {
        let y = first.y + 2.0 * f32(j) + 0.5;
        let y1 = cubic((y + 1.0 - x.y) / s.y);
        let wy = cubic((y - x.y) / s.y) + y1;
        if abs(wy) < 1e-3 {
            continue;
        }
        let qy = y + clamp(y1 / wy, 0.0, 1.0);
        for (var i = 0; i < n.x; i++) {
            let q = first.x + 2.0 * f32(i) + 0.5;
            let x1 = cubic((q + 1.0 - x.x) / s.x);
            let wx = cubic((q - x.x) / s.x) + x1;
            if abs(wx) < 1e-3 {
                continue;
            }
            sum += wx * wy * tap(t, vec2f(q + clamp(x1 / wx, 0.0, 1.0), qy), size);
            all += wx * wy;
        }
    }
    return sum / all;
}

// Random numbers made of whole numbers only, so that every graphics card gets the same ones.
fn rand(x: i32, y: i32, z: i32) -> vec3f {
    var v = vec3u(bitcast<u32>(x), bitcast<u32>(y), bitcast<u32>(z)) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3f(v >> vec3u(8u)) / 16777216.0;
}

// How much of a pixel lies in a rectangle with round corners. p: position, e: left, top, right,
// bottom, r: radius, k: pixels in a unit of these.
fn inside(p: vec2f, e: vec4f, r: f32, k: f32) -> f32 {
    if r > 0.0 {
        let h = (e.zw - e.xy) * 0.5;
        let q = abs(p - (e.xy + e.zw) * 0.5) - h + r;
        return clamp(0.5 - (length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r) * k, 0.0, 1.0);
    }
    let a = clamp((p - e.xy) * k + 0.5, vec2f(0.0), vec2f(1.0));
    let b = clamp((e.zw - p) * k + 0.5, vec2f(0.0), vec2f(1.0));
    let c = max(a + b - 1.0, vec2f(0.0));
    return c.x * c.y;
}

// Smooth random values, 0..1, that change with all three coordinates.
fn slice(i: vec3i, k: vec2f) -> f32 {
    let a = mix(rand(i.x, i.y, i.z).x, rand(i.x + 1, i.y, i.z).x, k.x);
    let b = mix(rand(i.x, i.y + 1, i.z).x, rand(i.x + 1, i.y + 1, i.z).x, k.x);
    return mix(a, b, k.y);
}
// Without a loop that writes v[z]: Direct3D's compiler gives up on those.
fn noise(x: vec3f) -> f32 {
    let i = vec3i(floor(x));
    let f = x - floor(x);
    let k = f * f * (3.0 - 2.0 * f);
    return mix(slice(i, k.xy), slice(i + vec3i(0, 0, 1), k.xy), k.z);
}

// Noise with finer noise on it, about 0..1.
fn clouds(x: vec3f) -> f32 {
    return 0.52 * noise(x) + 0.27 * noise(x * 2.03 + 17.0) + 0.14 * noise(x * 4.1 + 31.0) + 0.07 * noise(x * 8.3 + 57.0);
}

// The colours of something that glows: red hot, orange, yellow, white. k: its main colour
fn hot(v: f32, k: vec3f) -> vec3f {
    let x = clamp(v, 0.0, 1.5);
    let white = vec3f(1.0, 0.96, 0.82);
    return k * k * smoothstep(0.0, 0.35, x) * 0.7 + (k - k * k * 0.7) * smoothstep(0.2, 0.6, x) + (white - k) * smoothstep(0.55, 1.05, x);
}

// 1 at 0, falling to both sides.
fn bell(x: f32) -> f32 {
    return exp(-x * x);
}
