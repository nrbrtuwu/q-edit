// Measuring a picture (cs_...) and drawing the result (fs_scope).
struct Scope {
    size: vec2u,    // of the picture
    out: vec2f,     // of the drawing
    kind: u32,      // 0 waveform, 1 parade, 2 vectorscope, 3 histogram
    step: u32,      // every how many pixels one is counted
    scale: f32,     // pixels of the drawing per point on screen
    pad: f32,
}
const COLS = 512u;     // most columns of a waveform
const PEAKS = 1024u;   // of the histogram, behind its 4 x 256 numbers
const REACH = 0.64;    // of the vectorscope, from its centre to its edge

@group(0) @binding(0) var<uniform> s: Scope;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> count: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read> counted: array<u32>;

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// How many counted pixels there are across and down, how many of those across share a column (as
// many in each, or there would be stripes), and how many columns that makes.
fn columns() -> vec4u {
    let n = (s.size + s.step - 1u) / s.step;
    let each = (n.x + COLS - 1u) / COLS;
    return vec4u(n, each, (n.x + each - 1u) / each);
}

@compute @workgroup_size(8, 8)
fn cs_count(@builtin(global_invocation_id) id: vec3u) {
    let at = id.xy * s.step;
    if at.x >= s.size.x || at.y >= s.size.y {
        return;
    }
    let c = clamp(textureLoad(picture, at, 0).rgb, vec3f(0.0), vec3f(1.0));
    let l = luma(c);
    let v = vec4u(vec4f(c, l) * 255.0 + 0.5);
    let col = id.x / columns().z;
    switch s.kind {
        case 0u: { atomicAdd(&count[col * 256u + v.w], 1u); }
        case 1u: {
            for (var i = 0u; i < 3u; i++) {
                atomicAdd(&count[(i * COLS + col) * 256u + v[i]], 1u);
            }
        }
        case 2u: {
            let q = vec2f((c.b - l) / 1.8556, (c.r - l) / 1.5748) / REACH * 0.5 + 0.5;
            let i = vec2u(clamp(q, vec2f(0.0), vec2f(0.999)) * 256.0);
            atomicAdd(&count[i.y * 256u + i.x], 1u);
        }
        default: {
            for (var i = 0u; i < 4u; i++) {
                atomicAdd(&count[i * 256u + v[i]], 1u);
            }
        }
    }
}

// The highest bar, without the very first and last: clipped parts would flatten all others.
@compute @workgroup_size(1)
fn cs_peak() {
    for (var i = 0u; i < 4u; i++) {
        var most = 1u;
        for (var j = 2u; j < 254u; j++) {
            most = max(most, atomicLoad(&count[i * 256u + j]));
        }
        atomicStore(&count[PEAKS + i], most);
    }
}

@vertex
fn vs_scope(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}

// Between the four nearest numbers of a table with rows of `wide`.
fn between(first: u32, x: vec2f, wide: u32, high: u32) -> f32 {
    let q = clamp(x - 0.5, vec2f(0.0), vec2f(f32(wide - 1u), f32(high - 1u)));
    let i = vec2u(q);
    let j = min(i + 1u, vec2u(wide - 1u, high - 1u));
    let f = q - vec2f(i);
    let a = mix(f32(counted[first + i.y * wide + i.x]), f32(counted[first + i.y * wide + j.x]), f.x);
    let b = mix(f32(counted[first + j.y * wide + i.x]), f32(counted[first + j.y * wide + j.x]), f.x);
    return mix(a, b, f.y);
}

// How many pixels were counted in the part of a table that a pixel of the drawing covers. x: its
// middle, f: its size, both in fields of the table.
fn sum(first: u32, x: vec2f, f: vec2f, high: u32) -> f32 {
    let n = clamp(vec2i(ceil(f)), vec2i(1), vec2i(5));
    var all = 0.0;
    for (var j = 0; j < n.y; j++) {
        for (var i = 0; i < n.x; i++) {
            all += between(first, x + ((vec2f(f32(i), f32(j)) + 0.5) / vec2f(n) - 0.5) * f, 256u, high);
        }
    }
    return all / f32(n.x * n.y) * max(f.x, 1.0) * max(f.y, 1.0);
}

fn line(far: f32, wide: f32) -> f32 {
    return clamp(wide * 0.5 + 0.5 - abs(far), 0.0, 1.0);
}

fn over(a: vec4f, b: vec4f) -> vec4f {
    return a + b * (1.0 - a.a);
}

@fragment
fn fs_scope(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let k = s.scale;
    let cols = columns();
    let grid = vec4f(1.0) * 0.13;
    var o = vec4f(0.0);
    switch s.kind {
        case 0u, 1u: {
            let edge = 6.0 * k;
            let y = 1.0 - (f.y - edge) / (s.out.y - 2.0 * edge);
            for (var i = 0; i <= 4; i++) {
                o = max(o, grid * line((y - f32(i) * 0.25) * (s.out.y - 2.0 * edge), k));
            }
            var part = 0u;
            var x = f.x / s.out.x;
            var ink = vec3f(0.86, 0.9, 0.88);
            if s.kind == 1u {
                part = min(u32(x * 3.0), 2u);
                let gap = 4.0 * k * 3.0 / s.out.x;
                x = (x * 3.0 - f32(part) - gap * 0.5) / (1.0 - gap);
                ink = array<vec3f, 3>(vec3f(1.0, 0.36, 0.33), vec3f(0.36, 0.9, 0.45), vec3f(0.4, 0.62, 1.0))[part];
            }
            if x >= 0.0 && x <= 1.0 && y > -0.01 && y < 1.01 {
                // as a share of all pixels of its columns
                let wide = f32(cols.w) / s.out.x * select(1.0, 3.0, s.kind == 1u);
                let f = vec2f(256.0 / (s.out.y - 2.0 * edge), wide);
                let n = sum(part * COLS * 256u, vec2f(y * 255.0 + 0.5, x * f32(cols.w)), f, cols.w);
                let t = 1.0 - exp(-n / (f32(cols.y * cols.z) * max(wide, 1.0)) * 24.0);
                o = over(vec4f(ink * t, t), o);
            }
        }
        case 2u: {
            let half = min(s.out.x, s.out.y) * 0.5 - 3.0 * k;
            let q = (f.xy - s.out * 0.5) / half * vec2f(1.0, -1.0);   // -1..1, blue to the right, red up
            let r = length(q);
            o = grid * max(line((r - 1.0) * half, k), step(r, 1.0) * max(line(q.x * half, k), line(q.y * half, k)));
            // where 75 % red, magenta, blue, cyan, green and yellow lie
            for (var i = 0; i < 6; i++) {
                let c = 0.75 * array<vec3f, 6>(vec3f(1.0, 0.0, 0.0), vec3f(1.0, 0.0, 1.0), vec3f(0.0, 0.0, 1.0),
                    vec3f(0.0, 1.0, 1.0), vec3f(0.0, 1.0, 0.0), vec3f(1.0, 1.0, 0.0))[i];
                let l = luma(c);
                let at = vec2f((c.b - l) / 1.8556, (c.r - l) / 1.5748) / REACH;
                let e = abs(q - at) * half;
                let box = line(max(e.x, e.y) - 6.0 * k, 1.2 * k);
                o = max(o, vec4f(mix(vec3f(0.5), c / 0.75, 0.55), 1.0) * box * 0.75);
            }
            // skin of any shade lies along this line
            let skin = vec2f(-0.5446, 0.8387);
            let along = dot(q, skin);
            let far = abs(q.x * skin.y - q.y * skin.x) * half;
            o = max(o, vec4f(0.95, 0.78, 0.62, 1.0) * 0.42 * line(far, k) * step(0.0, along) * step(r, 1.0));
            if r < 1.0 {
                let n = sum(0u, (q * 0.5 + 0.5) * 256.0, vec2f(128.0 / half), 256u);
                let t = 1.0 - exp(-n / f32(cols.x * cols.y) * 2600.0);
                let c = q * REACH;
                let red = 0.62 + 1.5748 * c.y;
                let blue = 0.62 + 1.8556 * c.x;
                let ink = clamp(vec3f(red, (0.62 - 0.2126 * red - 0.0722 * blue) / 0.7152, blue), vec3f(0.12), vec3f(1.0));
                o = over(vec4f(ink * t, t), o);
            }
        }
        default: {
            let edge = 4.0 * k;
            let x = (f.x / s.out.x) * 255.0;
            let y = (s.out.y - edge - f.y) / (s.out.y - 2.0 * edge);
            for (var i = 0; i <= 4; i++) {
                o = max(o, grid * line(f.x - f32(i) * 0.25 * (s.out.x - 1.0) - 0.5, k));
            }
            let i = min(u32(x), 254u);
            var c = vec3f(0.0);
            for (var j = 0u; j < 3u; j++) {
                let n = mix(f32(counted[j * 256u + i]), f32(counted[j * 256u + i + 1u]), fract(x));
                let high = sqrt(n / f32(counted[PEAKS + j])) * 0.94;
                c[j] = clamp((high - y) * s.out.y + 0.5, 0.0, 1.0);
            }
            let some = max(c.r, max(c.g, c.b));
            let every = min(c.r, min(c.g, c.b));
            let ink = c * vec3f(0.86, 0.72, 0.95) * mix(0.75, 0.72, every);
            o = over(vec4f(ink * step(0.0, y), some * 0.8 * step(0.0, y)), o);
        }
    }
    return o;
}
