// Draws one picture: scaled, turned, with its colours, cropped, over what is there.
// Layer space: pixels as large as those of the canvas, 0, 0 = the picture's centre, not turned.
struct Draw {
    m: vec4f,       // the layer's x and y axis on the canvas
    at: vec2f,      // its centre there
    canvas: vec2f,  // size of the canvas
    rect: vec4f,    // what to draw, in layer space: left, top, right, bottom
    src: vec4f,     // texel at the layer's centre, texels per layer pixel (negative = flipped)
    tex: vec2f,     // texels of the source
    kind: u32,      // 0 colour, 1 RGBA, 2 YUV 4:2:0, 3 RGBA lying on the canvas, 4 stripes
    flags: u32,
    edge: vec4f,    // the visible part: left, top, right, bottom
    soft: vec4f,    // width of its soft sides
    color: vec4f,   // of kind 0 and 4; the others are multiplied by it
    round: f32,
    opacity: f32,
    unit: f32,      // layer pixels in a pixel of the sequence
    seed: f32,
    gain: vec4f,    // rgb; w = vignette
    lift: vec4f,    // rgb; w = grain
    gamma: vec4f,
    tone: vec4f,    // brightness, contrast, highlights, shadows
    ends: vec4f,    // whites, blacks, where the roll-off begins and how strong it is
    chroma: vec4f,  // saturation, vibrance, cos and sin of the hue
    middle: vec4f,  // centre and half the size of the part the vignette fits
}
@group(0) @binding(0) var<uniform> d: Draw;

const EXACT = 1u;
const GAINS = 2u;
const CURVE = 4u;
const CHROMA = 8u;
const VIGNETTE = 16u;
const GRAIN = 32u;
const EDGE = 64u;
const ELLIPSE = 128u;
const ROUGH = 256u;

fn has(f: u32) -> bool {
    return (d.flags & f) != 0u;
}

struct V {
    @builtin(position) pos: vec4f,
    @location(0) p: vec2f,
}

@vertex
fn vs_draw(@builtin(vertex_index) i: u32) -> V {
    let p = mix(d.rect.xy, d.rect.zw, vec2f(f32(i & 1u), f32(i >> 1u)));
    let x = (d.at + d.m.xy * p.x + d.m.zw * p.y) / d.canvas;
    return V(vec4f(x.x * 2.0 - 1.0, 1.0 - x.y * 2.0, 0.0, 1.0), p);
}

fn texel(t: texture_2d<f32>, x: vec2f, size: vec2f, s: vec2f) -> vec4f {
    if has(EXACT) {
        return textureLoad(t, clamp(vec2i(floor(x)), vec2i(0), vec2i(size) - 1), 0);
    }
    if has(ROUGH) {   // will be blurred anyway
        let n = clamp(vec2i(ceil(s * 0.5)), vec2i(1), vec2i(8));
        var sum = vec4f(0.0);
        for (var j = 0; j < n.y; j++) {
            for (var i = 0; i < n.x; i++) {
                sum += tap(t, x + ((vec2f(f32(i), f32(j)) + 0.5) / vec2f(n) - 0.5) * s, size);
            }
        }
        return sum / f32(n.x * n.y);
    }
    return resample(t, x, size, s);
}

// BT.709, limited range. The colour planes have half the size; their samples lie on every other
// luma sample of a row (as in H.264 and H.265), between two rows.
fn yuv(x: vec2f, s: vec2f) -> vec3f {
    let y = texel(t0, x, d.tex, s).r;
    let size = vec2f(textureDimensions(t1));
    let cx = x * 0.5 + vec2f(0.25, 0.0);
    let cs = s * 0.5;
    var c: vec2f;
    if max(cs.x, cs.y) <= 1.0 {
        c = vec2f(tap(t1, cx, size).r, tap(t2, cx, size).r);
    } else {
        let k = max(cs, vec2f(1.0));
        c = vec2f(texel(t1, cx, size, k).r, texel(t2, cx, size, k).r);
    }
    let l = (y * 255.0 - 16.0) / 219.0;
    let p = (c * 255.0 - 128.0) / 224.0;
    return vec3f(l + 1.5748 * p.y, l - 0.1873243 * p.x - 0.4681243 * p.y, l + 1.8556 * p.x);
}

// All that makes tones lighter or darker, for one value. Black stays black, white stays white and
// it always rises, so nothing is cut off or turned around.
fn curve(v: f32) -> f32 {
    var x = max(v, 0.0);
    let blacks = d.ends.y;
    if blacks > 0.0 {
        let q = max(1.0 - x, 0.0);
        x += 0.15 * blacks * q * q * q * q;
    } else if blacks < 0.0 {
        let t = -0.15 * blacks;
        x = x * x / (x + t) * (1.0 + t);
    }
    let w = min(x, 1.2);
    x *= 1.0 + 0.3 * d.ends.x * w * w;
    if x > d.ends.z {
        let o = x - d.ends.z;
        x = d.ends.z + o / (1.0 + o * d.ends.w);
    }
    var z = min(x, 1.0);
    x += d.tone.x * z * (1.0 - z);
    z = min(x, 1.0);
    let q = 1.0 - z;
    let high = d.tone.z;
    let low = d.tone.w;
    x += 9.48 * z * q * (z * z * high * select(0.2, 0.1, high > 0.0) + q * q * low * select(0.1, 0.2, low > 0.0));
    let c = d.tone.y;
    const MID = 0.45;
    if c != 0.0 {
        let k = select(1.0 / (1.0 - 0.8 * c), 1.0 + 0.8 * c, c > 0.0);
        let flat = MID + (x - MID) * (1.0 + 0.45 * c);
        if x < MID {
            x = MID * pow(max(x, 0.0) / MID, k);
        } else {
            x = 1.0 - (1.0 - MID) * pow(max(1.0 - x, 0.0) / (1.0 - MID), k);
        }
        // less contrast: half of it as a haze, which also lifts the blacks
        x = select(x, mix(x, flat, 0.5), c < 0.0);
    }
    return x;
}

// How many times stronger a colour can get at this brightness until a channel is black or white.
// q: its distance from grey
fn room(l: f32, q: vec3f) -> f32 {
    let hi = max(q.r, max(q.g, q.b));
    let lo = min(q.r, min(q.g, q.b));
    return min((1.0 - min(l, 1.0)) / max(hi, 1e-5), max(l, 0.0) / max(-lo, 1e-5));
}

fn grade(rgb: vec3f) -> vec3f {
    var c = rgb;
    if has(GAINS) {
        c = pow(max(c * d.gain.rgb + d.lift.rgb, vec3f(0.0)), d.gamma.rgb);
    }
    if has(CURVE) {
        // the curve moves the strongest and the weakest channel, the third keeps its place between
        // them: more contrast, but the same hue
        let hi = max(c.r, max(c.g, c.b));
        let lo = min(c.r, min(c.g, c.b));
        let a = curve(lo);
        if hi - lo > 1e-5 {
            let b = curve(hi);
            c = a + (c - lo) * (b - a) / (hi - lo);
            // half of what this does to the saturation is taken back: lifted shadows don't turn
            // grey, contrast doesn't make colours glaring
            let change = (hi - lo) / max(hi, 1e-4) * max(b, 1e-4) / max(b - a, 1e-4);
            let l = luma(c);
            c = l + (c - l) * clamp(sqrt(change), 0.5, clamp(room(l, c - l), 1.0, 1.8));
        } else {
            c = vec3f(a);
        }
    }
    if has(CHROMA) {
        let l = luma(c);
        var q = c - l;
        if d.chroma.w != 0.0 || d.chroma.z != 1.0 {
            let b = q.b / 1.8556;
            let r = q.r / 1.5748;
            q.b = 1.8556 * (b * d.chroma.z - r * d.chroma.w);
            q.r = 1.5748 * (b * d.chroma.w + r * d.chroma.z);
            q.g = -(0.2126 * q.r + 0.0722 * q.b) / 0.7152;
        }
        let hi = max(q.r, max(q.g, q.b));
        let lo = min(q.r, min(q.g, q.b));
        let most = room(l, q);
        var k = d.chroma.x;
        let v = d.chroma.y;
        if v > 0.0 {
            // pale colours get more than strong ones, skin gets little
            let sat = clamp((hi - lo) / max(l + hi, 1e-4), 0.0, 1.0);
            let to = vec2f(q.b / 1.8556, q.r / 1.5748);
            let skin = smoothstep(0.82, 0.98, dot(to, vec2f(-0.5446, 0.8387)) / max(length(to), 1e-5));
            k *= 1.0 + 1.3 * v * pow(1.0 - sat, 1.3) * (1.0 - 0.65 * skin);
        } else {
            k *= 1.0 + 0.85 * v;
        }
        if k > 1.0 {
            let more = max(most - 1.0, 0.0);
            k = 1.0 + more * (1.0 - exp(-(k - 1.0) / max(more, 1e-4)));
        }
        c = l + q * min(k, max(most, 0.0));
    }
    return c;
}

// Soft grains, about -1..1.
fn grain(p: vec2f) -> f32 {
    let g = p / (d.unit * 1.5);
    let i = vec2i(floor(g));
    let f = smoothstep(vec2f(0.0), vec2f(1.0), g - floor(g));
    let z = i32(d.seed);
    let a = mix(rand(i.x, i.y, z), rand(i.x + 1, i.y, z), f.x);
    let b = mix(rand(i.x, i.y + 1, z), rand(i.x + 1, i.y + 1, z), f.x);
    let n = mix(a, b, f.y);
    return (n.x + n.y + n.z - 1.5) * 1.4;
}

fn cover(p: vec2f) -> f32 {
    if !has(EDGE) {
        return 1.0;
    }
    let k = length(d.m.xy);
    if has(ELLIPSE) {
        let r = max((d.edge.zw - d.edge.xy) * 0.5, vec2f(1e-3));
        let q = p - (d.edge.xy + d.edge.zw) * 0.5;
        let a = length(q / r);
        let far = a * (a - 1.0) / max(length(q / (r * r)), 1e-6);
        let soft = smoothstep(0.0, max(d.soft.x, 1e-3), -far);
        return clamp(0.5 - far * k, 0.0, 1.0) * mix(1.0, soft, step(1e-3, d.soft.x));
    }
    let a = smoothstep(vec4f(0.0), max(d.soft, vec4f(1e-3)), vec4f(p - d.edge.xy, d.edge.zw - p));
    let s = mix(vec4f(1.0), a, step(vec4f(1e-3), d.soft));
    return inside(p, d.edge, d.round, k) * s.x * s.y * s.z * s.w;
}

@fragment
fn fs_draw(v: V) -> @location(0) vec4f {
    let p = v.p;
    let x = d.src.xy + p * d.src.zw;
    let s = max(abs(d.src.zw) / length(d.m.xy), vec2f(1.0));
    var c = vec4f(d.color.rgb * d.color.a, d.color.a);
    switch d.kind {
        case 1u: {
            let t = max(texel(t0, x, d.tex, s), vec4f(0.0));
            c = vec4f(t.rgb * d.color.rgb, min(t.a, 1.0));
        }
        case 2u: {
            c = vec4f(yuv(x, s) * d.color.rgb, 1.0);
        }
        case 3u: {
            c = textureLoad(t0, clamp(vec2i(floor(v.pos.xy - d.src.xy)), vec2i(0), vec2i(d.tex) - 1), 0);
        }
        case 4u: {
            let w = (p.x + p.y) / (d.unit * 40.0);
            let on = clamp((abs(fract(w) - 0.5) - 0.25) * d.unit * 28.0 + 0.5, 0.0, 1.0);
            c = vec4f(d.color.rgb * (1.0 + 0.45 * on), 1.0);
        }
        default: {}
    }
    if (d.flags & 62u) != 0u && c.a > 1e-4 {
        var rgb = grade(c.rgb / c.a);
        if has(VIGNETTE) {
            let r = length((p - d.middle.xy) / d.middle.zw) / 1.41421356;
            let f = 0.9 * d.gain.w * smoothstep(0.3, 1.1, r);
            if f > 0.0 {
                rgb *= 1.0 - f;
            } else {
                rgb = 1.0 - (1.0 - rgb) * (1.0 + 0.7 * f);
            }
        }
        if has(GRAIN) {
            let l = clamp(luma(rgb), 0.0, 1.0);
            rgb += grain(p) * d.lift.w * (0.35 + 2.6 * l * (1.0 - l));
        }
        c = vec4f(rgb * c.a, c.a);
    }
    return max(c, vec4f(0.0)) * (cover(p) * d.opacity);
}
