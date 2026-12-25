// Effects. t0 is the picture as large as it is shown, not turned yet. Everything that moves depends
// only on u.time, so preview and export show the same.

// ---- blur

// Half the size: every texel is the mean of four.
@fragment
fn fs_half(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return here(f.xy * 2.0);
}

// p[0] = direction, sigma. Two texels at a time with the sampler's own interpolation.
@fragment
fn fs_gauss(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let s = u.p[0].z;
    var sum = here(f.xy);
    var all = 1.0;
    let n = i32(ceil(s * 3.0));
    for (var i = 1; i <= n; i += 2) {
        let a = exp(-0.5 * f32(i * i) / (s * s));
        let b = exp(-0.5 * f32((i + 1) * (i + 1)) / (s * s));
        let w = max(a + b, 1e-20);
        let o = u.p[0].xy * (f32(i) + b / w);
        sum += w * (here(f.xy + o) + here(f.xy - o));
        all += 2.0 * w;
    }
    return sum / all;
}

// p[0].x = texels of t0 per pixel
@fragment
fn fs_up(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return max(resample(t0, f.xy * u.p[0].x, u.size, vec2f(1.0)), vec4f(0.0));
}

// p[0] = step, number of samples
@fragment
fn fs_line(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let n = u.p[0].z;
    var sum = vec4f(0.0);
    for (var i = 0.0; i < n; i += 1.0) {
        sum += here(f.xy + u.p[0].xy * (i - (n - 1.0) * 0.5));
    }
    return sum / n;
}

// p[0] = centre, factor from sample to sample, number of samples
@fragment
fn fs_zoom(@builtin(position) f: vec4f) -> @location(0) vec4f {
    var sum = vec4f(0.0);
    var k = 1.0;
    for (var i = 0.0; i < u.p[0].w; i += 1.0) {
        sum += here(u.p[0].xy + (f.xy - u.p[0].xy) * k);
        k *= u.p[0].z;
    }
    return sum / u.p[0].w;
}

// The mean colour of every square. p[0] = size of a square, the first one on the canvas
@fragment
fn fs_cells(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = u.p[0].x;
    let corner = (floor(f.xy) + u.p[0].yz) * a - u.pic * 0.5 - u.at;
    let n = clamp(i32(ceil(a * 0.5)), 1, 16);
    var sum = vec4f(0.0);
    var count = 0.0;
    for (var j = 0; j < n; j++) {
        for (var i = 0; i < n; i++) {
            let x = corner + (vec2f(f32(i), f32(j)) + 0.5) * a / f32(n);
            if x.x >= 0.0 && x.y >= 0.0 && x.x <= u.size.x && x.y <= u.size.y {
                sum += here(x);
                count += 1.0;
            }
        }
    }
    return sum / max(count, 1.0);
}

@fragment
fn fs_squares(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let i = floor((f.xy + u.at + u.pic * 0.5) / u.p[0].x) - u.p[0].yz;
    return textureLoad(t1, vec2i(i), 0);
}

// ---- light

fn shine(c: vec4f, least: f32) -> vec4f {
    let k = smoothstep(least - 0.08, least + 0.32, max(c.r, max(c.g, c.b)));
    return c * k * k;
}

// p[0].x = how bright something must be to shine
@fragment
fn fs_bright(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return shine(here(f.xy), u.p[0].x);
}

// t1, t2: the light close to its source and far around it; p[0] = amount, the number above
@fragment
fn fs_glow(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    // what shines itself gets little of it: light spreads into the dark, but clouds keep their shape
    let light = tap(t1, f.xy, u.size).rgb * 0.9 + tap(t2, f.xy, u.size).rgb * 1.5;
    let g = max(light - 1.8 * shine(c, u.p[0].y).rgb, vec3f(0.0));
    let l = 1.0 - exp(-u.p[0].x * g);
    let a = c.a + max(l.r, max(l.g, l.b)) * (1.0 - c.a);
    return vec4f(c.rgb + l * (1.0 - clamp(c.rgb, vec3f(0.0), vec3f(1.0))), a);
}

// Two clouds of light at the sides and a streak wander over the picture.
@fragment
fn fs_leak(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let wide = u.pic.x / max(u.pic.y, 1.0) * 0.5;
    let x = (f.xy + u.at) / max(u.pic.y, 1.0);
    let t = u.time * u.p[0].y * 1.6 + 1.0;
    let k = u.p[1].rgb;
    let hot = mix(k, vec3f(1.0, 0.92, 0.6), 0.65);
    let deep = k * vec3f(1.0, 0.55, 0.3);
    // both are higher than wide, like light through a gap of the camera's back
    let a = (x - vec2f(-wide * (1.05 + 0.2 * sin(t * 0.7)), 0.35 * sin(t * 0.53))) * vec2f(1.35, 0.8);
    let b = (x - vec2f(wide * (1.1 + 0.2 * cos(t * 0.41)), 0.4 * cos(t * 0.37 + 1.0))) * vec2f(1.2, 0.7);
    let turn = 0.5 + 0.25 * sin(t * 0.3);
    let s = dot(x, vec2f(cos(turn), sin(turn))) - wide * 1.2 * sin(t * 0.45 + 0.9);
    let r = vec2f(dot(a, a), dot(b, b));
    var l = deep * 1.5 * exp(-r.x * 1.8) + k * 1.4 * exp(-r.x * 4.5) + hot * 1.5 * exp(-r.x * 14.0);
    l += deep * 1.3 * exp(-r.y * 2.2) + k * 0.9 * exp(-r.y * 6.0) + hot * 0.7 * exp(-r.y * 18.0);
    l += deep * 0.3 * exp(-s * s * 7.0) + hot * 0.22 * exp(-s * s * 45.0);
    l = 1.0 - exp(-1.05 * u.p[0].x * (1.0 + 0.08 * sin(t * 3.3)) * l);
    // it covers some of what is under it, or orange over a blue sky would be pink
    let under = c.rgb * (1.0 - 0.45 * l.r * (vec3f(1.0) - k));
    return vec4f(under + l * max(c.a - under, vec3f(0.0)), c.a);
}

// ---- colour

// p[0] = which, amount, steps; p[1] = colour
@fragment
fn fs_colour(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let t = here(f.xy);
    let c = clamp(t.rgb / max(t.a, 1e-5), vec3f(0.0), vec3f(1.0));
    let l = luma(c);
    var o = vec3f(l);
    switch u32(u.p[0].x) {
        case 0u: {}
        case 1u: {   // from dark brown over tan to cream
            let q = 1.0 - l;
            o = q * q * vec3f(0.07, 0.035, 0.015) + 2.0 * l * q * vec3f(0.62, 0.42, 0.24) + l * l * vec3f(1.0, 0.95, 0.83);
        }
        case 2u: {
            o = 1.0 - c;
        }
        case 3u: {   // the colour where it is as bright as the picture, black and white at the ends
            let k = u.p[1].rgb;
            let m = clamp(luma(k), 0.12, 0.88);
            o = select(mix(k, vec3f(1.0), (l - m) / (1.0 - m)), k * l / m, l < m);
        }
        default: {
            let n = u.p[0].z;
            o = min(floor(c * n), vec3f(n - 1.0)) / (n - 1.0);
        }
    }
    return vec4f(mix(c, o, u.p[0].y) * t.a, t.a);
}

fn entry(i: i32) -> vec3f {
    let w = i32(textureDimensions(t1).x);
    return textureLoad(t1, vec2i(i % w, i / w), 0).rgb;
}

// t1: first the cube, then the curve. p[0] = side of the cube, length of the curve, amount;
// p[1], p[2] = first value and step of the cube, p[3], p[4] = of the curve
@fragment
fn fs_lut(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let t = here(f.xy);
    let c = t.rgb / max(t.a, 1e-5);
    var o = c;
    let n = i32(u.p[0].x);
    let long = i32(u.p[0].y);
    if long > 1 {
        let x = clamp((o - u.p[3].rgb) * u.p[4].rgb, vec3f(0.0), vec3f(f32(long - 1)));
        let i = min(vec3i(x), vec3i(long - 2));
        let q = x - vec3f(i);
        let s = n * n * n;
        o = vec3f(
            mix(entry(s + i.r).r, entry(s + i.r + 1).r, q.r),
            mix(entry(s + i.g).g, entry(s + i.g + 1).g, q.g),
            mix(entry(s + i.b).b, entry(s + i.b + 1).b, q.b));
    }
    if n > 1 {
        let x = clamp((o - u.p[1].rgb) * u.p[2].rgb, vec3f(0.0), vec3f(f32(n - 1)));
        let i = min(vec3i(x), vec3i(n - 2));
        let q = x - vec3f(i);
        let k = vec3i(1, n, n * n);
        let s = i.r + i.g * n + i.b * n * n;
        // tetrahedral: along the edges in the order of the channels, so greys stay grey
        var a: i32;
        var b: i32;
        var w: vec3f;
        if q.r >= q.g {
            if q.g >= q.b { a = k.x; b = k.x + k.y; w = q.rgb; }
            else if q.r >= q.b { a = k.x; b = k.x + k.z; w = q.rbg; }
            else { a = k.z; b = k.x + k.z; w = q.brg; }
        } else {
            if q.b >= q.g { a = k.z; b = k.y + k.z; w = q.bgr; }
            else if q.b >= q.r { a = k.y; b = k.y + k.z; w = q.gbr; }
            else { a = k.y; b = k.x + k.y; w = q.grb; }
        }
        o = entry(s) * (1.0 - w.x) + entry(s + a) * (w.x - w.y) + entry(s + b) * (w.y - w.z) + entry(s + k.x + k.y + k.z) * w.z;
    }
    return vec4f(mix(c, o, u.p[0].z) * t.a, t.a);
}

// ---- keying

fn ycc(c: vec3f) -> vec3f {
    let y = luma(c);
    return vec3f(y, (c.b - y) / 1.8556, (c.r - y) / 1.5748);
}

// p[0] = tolerance, softness, spill; p[1] = the colour
@fragment
fn fs_chroma(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let t = here(f.xy);
    let r = max(u.unit, 1.0);
    // files have only a quarter of the colour, so it is evened out a little
    let s = (2.0 * t + here(f.xy + vec2f(r, 0.0)) + here(f.xy - vec2f(r, 0.0)) + here(f.xy + vec2f(0.0, r)) + here(f.xy - vec2f(0.0, r))) / 6.0;
    let key = ycc(u.p[1].rgb);
    let strong = max(length(key.yz), 0.02);
    let way = key.yz / strong;
    let c = ycc(s.rgb / max(s.a, 1e-5));
    // how much of the key's colour is in it: 1 = as much as in the key, whatever light falls on it
    let tol = u.p[0].x;
    let far = dot(c.yz, way) - abs(c.y * way.y - c.z * way.x) * mix(1.7, 0.5, tol);
    let m = max(far, 0.0) / strong * max(key.x, 0.12) / max(c.x, 0.12);
    let gone = mix(0.95, 0.25, tol);
    let kept = gone * (1.0 - mix(0.06, 0.95, u.p[0].y));
    let a = 1.0 - smoothstep(kept, gone, m);
    // its reflection on what is left
    var q = ycc(t.rgb / max(t.a, 1e-5));
    let spill = max(dot(q.yz, way) - abs(q.y * way.y - q.z * way.x) * 0.4, 0.0) * u.p[0].z;
    q = vec3f(q.x, q.yz - way * spill);
    let red = q.x + 1.5748 * q.z;
    let blue = q.x + 1.8556 * q.y;
    let green = (q.x - 0.2126 * red - 0.0722 * blue) / 0.7152;
    return vec4f(max(vec3f(red, green, blue), vec3f(0.0)), 1.0) * (t.a * a);
}

// p[0] = from, to, softness: brightness outside of that goes
@fragment
fn fs_luma(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let t = here(f.xy);
    let l = luma(t.rgb / max(t.a, 1e-5));
    let s = max(u.p[0].z * 0.5, 0.002);
    let low = select(1.0, smoothstep(u.p[0].x - s, u.p[0].x + s, l), u.p[0].x > 0.0);
    let high = select(1.0, 1.0 - smoothstep(u.p[0].y - s, u.p[0].y + s, l), u.p[0].y < 1.0);
    return t * low * high;
}

// ---- stylize

fn split(x: vec2f, o: vec2f) -> vec4f {
    let a = here(x - o);
    let b = here(x);
    let c = here(x + o);
    return vec4f(a.r, b.g, c.b, max(a.a, max(b.a, c.a)));
}

// p[0].xy = how far red goes one way and blue the other
@fragment
fn fs_split(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return split(f.xy, u.p[0].xy);
}

// p[0] = amount, speed
@fragment
fn fs_glitch(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let now = i32(floor(u.time * (4.0 + 18.0 * u.p[0].y)));
    // it comes in bursts
    let g = u.p[0].x * select(0.3, 1.0, rand(now / 4, 1, 2).x < 0.6);
    let q = f.xy + u.at + u.pic * 0.5;
    let y = q.y / u.unit;
    var shift = 0.0;
    for (var i = 0; i < 3; i++) {
        let high = 110.0 / (1.0 + 3.0 * f32(i));
        let r = rand(i32(floor(y / high + rand(now, i, 3).x * 9.0)), now, i);
        shift += (r.x - 0.5) * step(r.y, 0.12 + 0.35 * g) * (0.2 - 0.055 * f32(i));
    }
    let x = f.xy + vec2f(shift * g * u.pic.x, 0.0);
    var c = split(x, vec2f(g * 18.0 * u.unit * (0.4 + rand(now, 8, 8).x), 0.0));
    // a few blocks from somewhere else, some with their colours mixed up
    let row = i32(floor(y / 24.0));
    let r = rand(i32(floor(q.x / u.unit / 90.0 + rand(row, now, 21).x)), row, now + 51);
    if r.x < 0.06 * g {
        let o = split(x + vec2f((r.y - 0.5) * 0.4 * u.pic.x, (r.z - 0.5) * 0.3 * u.pic.y), vec2f(14.0 * u.unit, 0.0));
        c = vec4f(select(o.rgb, mix(o.rgb, o.brg, 0.5), r.z > 0.75), o.a);
    }
    // and lines of noise
    let line = rand(i32(floor(y / 3.0)), now, 77);
    if line.x < 0.025 * g {
        let n = rand(i32(floor(q.x / u.unit / 5.0)), i32(floor(y / 3.0)), now).x;
        c = vec4f(mix(c.rgb, vec3f(n) * c.a, 0.6), c.a);
    }
    return c;
}

// p[0] = amount, bend
@fragment
fn fs_tube(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let amount = u.p[0].x;
    let bend = u.p[0].y;
    let h = u.pic * 0.5;
    var n = (f.xy + u.at) / h;
    n *= 1.0 + bend * 0.13 * n.yx * n.yx;
    let x = n * h;
    let c = here(x - u.at);
    // Lines and stripes keep their size; where a preview is too small to show them, only the light
    // they take is left.
    let line = 4.0 * u.unit;
    let fine = smoothstep(1.8, 3.2, line);
    var k = vec3f(1.0 - amount * 0.62 * mix(0.5, 0.5 - 0.5 * cos(x.y / line * 2.0 * PI), fine));
    let third = fract(x.x / (3.0 * u.unit)) * 3.0;
    let mask = vec3f(step(third, 1.0), step(1.0, third) * step(third, 2.0), step(2.0, third));
    k *= 1.0 - amount * 0.3 * mix(vec3f(0.667), 1.0 - mask, smoothstep(2.2, 3.4, 3.0 * u.unit));
    k *= 1.0 + amount * 0.75;
    k *= 1.0 + amount * 0.05 * sin((n.y * 1.4 - u.time * 1.3) * 2.0);
    k *= 1.0 - (0.1 * amount + 0.2 * bend) * pow(dot(n, n) * 0.5, 2.0);
    let glass = inside(x, vec4f(-h, h), bend * 0.09 * min(h.x, h.y), 1.0);
    return vec4f(c.rgb * k * glass, c.a);
}

// How much of a pixel is ink: dots on a turned grid that grow and flow into each other.
fn ink(x: vec2f, turn: f32, cell: f32, want: f32) -> f32 {
    let a = radians(turn);
    let step_ = 2.0 * PI / cell;
    // the height up to which the dots cover as much of the paper as wanted
    let low = 0.5 - 0.5 * pow(1.0 - 2.0 * min(want, 1.0 - want), 1.571);
    let high = select(low, 1.0 - low, want > 0.5);
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {   // four points of the pixel
        let p = x + vec2f(f32(i & 1) - 0.5, f32(i >> 1) - 0.5) * 0.5;
        let q = vec2f(cos(a) * p.x + sin(a) * p.y, cos(a) * p.y - sin(a) * p.x) * step_;
        let s = 0.5 - 0.25 * (cos(q.x) + cos(q.y));   // 0 in the middle of a dot
        let slope = 0.25 * step_ * max(length(sin(q)), 0.25);
        sum += 0.25 * clamp((high - s) / slope + 0.5, 0.0, 1.0);
    }
    return mix(sum * smoothstep(0.0, 0.04, want), 1.0, smoothstep(0.96, 1.0, want));
}

// Four inks on white paper. t1: the picture with only what a dot can show; p[0] = size, amount
@fragment
fn fs_dots(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let t = here(f.xy);
    let m = tap(t1, f.xy, u.size);
    let want = 1.0 - clamp(m.rgb / max(m.a, 1e-5), vec3f(0.0), vec3f(1.0));
    let least = min(want.r, min(want.g, want.b));
    let black = least * smoothstep(0.2, 0.8, least);   // none on skin, much in the dark
    let cmy = (want - black) / max(1.0 - black, 1e-4);
    let x = f.xy + u.at;
    let s = u.p[0].x;
    var o = vec3f(0.985, 0.975, 0.95);
    o *= mix(vec3f(1.0), vec3f(1.0, 0.92, 0.08), ink(x, 0.0, s, cmy.b));
    o *= mix(vec3f(1.0), vec3f(0.02, 0.66, 0.92), ink(x, 15.0, s, cmy.r));
    o *= mix(vec3f(1.0), vec3f(0.92, 0.08, 0.5), ink(x, 75.0, s, cmy.g));
    o *= mix(vec3f(1.0), vec3f(0.1, 0.09, 0.11), ink(x, 45.0, s, black));
    return vec4f(mix(t.rgb, o * t.a, u.p[0].y), t.a);
}

// Lines in the colours of the picture on black.
@fragment
fn fs_edges(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let r = max(u.unit * 1.3, 0.8);
    var v: array<vec3f, 9>;
    for (var i = 0; i < 9; i++) {
        v[i] = here(f.xy + vec2f(f32(i % 3 - 1), f32(i / 3 - 1)) * r).rgb;
    }
    let gx = v[2] + 2.0 * v[5] + v[8] - v[0] - 2.0 * v[3] - v[6];
    let gy = v[6] + 2.0 * v[7] + v[8] - v[0] - 2.0 * v[1] - v[2];
    let m = sqrt(dot(gx, gx) + dot(gy, gy));
    let c = here(f.xy);
    let strong = max(v[4].r, max(v[4].g, v[4].b));
    let tone = mix(vec3f(1.0), v[4] / max(strong, 0.08), 0.6);
    let o = tone * smoothstep(0.12, 1.5, m) * 1.15;
    return vec4f(mix(c.rgb, min(o, vec3f(1.0)) * c.a, u.p[0].x), c.a);
}

// ---- distort

// Beyond the edge of the picture its mirror image goes on.
fn fold(x: vec2f) -> vec2f {
    if u.open.x > 0.5 {
        return x;
    }
    let first = -u.pic * 0.5 - u.at;
    let q = x - first;
    let m = q - floor(q / (2.0 * u.pic)) * 2.0 * u.pic;
    return first + u.pic - abs(u.pic - m);
}

// p[0] = direction across the mirror, how far it is from the middle
@fragment
fn fs_mirror(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let far = dot(f.xy + u.at, u.p[0].xy) - u.p[0].z;
    return here(fold(f.xy - max(2.0 * far, 0.0) * u.p[0].xy));
}

// p[0].x = how strong, -1..1; the corners stay where they are, or everything stays inside
@fragment
fn fs_lens(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let k = 0.62 * u.p[0].x;
    let h = u.pic * 0.5;
    let q = (f.xy + u.at) / length(h);
    var z = 1.0 - k * (1.0 - dot(q, q));
    if k < 0.0 {
        let s = min(h.x, h.y) / length(h);
        z /= 1.0 - k * (1.0 - s * s);
    }
    return max(resample(t0, q * z * length(h) - u.at, u.size, vec2f(1.0)), vec4f(0.0));
}

// p[0] = cos, sin of the turn (divided by the zoom), offset
@fragment
fn fs_shake(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let q = f.xy + u.at;
    let m = u.p[0].xy;
    let x = vec2f(m.x * q.x - m.y * q.y, m.y * q.x + m.x * q.y) + u.p[0].zw;
    return max(resample(t0, fold(x - u.at), u.size, vec2f(1.0)), vec4f(0.0));
}

// ---- around the picture

// Inside the edge, so it is seen on a picture that fills the frame, too.
// p[0] = the edge, p[1] = roundness, width, p[2] = colour
@fragment
fn fs_border(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let q = f.xy + u.at;
    let w = u.p[1].y;
    let e = u.p[0];
    let hole = vec4f(e.xy + w, e.zw - w);
    var k = inside(q, e, u.p[1].x, 1.0);
    if hole.z > hole.x && hole.w > hole.y {
        k *= 1.0 - inside(q, hole, max(u.p[1].x - w, 0.0), 1.0);
    }
    k *= u.p[2].a;
    return vec4f(u.p[2].rgb * k, k) + c * (1.0 - k);
}

// Around a shape: as far as the width from the nearest part of it.
@fragment
fn fs_outline(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let w = u.p[1].y;
    var a = c.a;
    const N = 48;
    for (var i = 0; i < N; i++) {
        let t = f32(i) * 2.0 * PI / f32(N);
        let way = vec2f(cos(t), sin(t)) * w;
        a = max(a, max(here(f.xy + way).a, max(here(f.xy + way * 0.66).a, here(f.xy + way * 0.33).a)));
    }
    let k = smoothstep(0.0, 1.0, a) * u.p[2].a * (1.0 - c.a);
    return c + vec4f(u.p[2].rgb * k, k);
}

// t1: the picture, blurred. p[0] = offset, opacity, p[1] = colour
@fragment
fn fs_shadow(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let k = tap(t1, f.xy - u.p[0].xy, u.size).a * u.p[0].z * (1.0 - c.a);
    return c + vec4f(u.p[1].rgb * k, k);
}

// Brightness only, and never far beyond what is around, so no white lines along edges.
@fragment
fn fs_sharpen(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let r = clamp(u.unit, 0.7, 2.5);
    let l = luma(c.rgb);
    var sum = 0.0;
    var hi = l;
    var lo = l;
    for (var i = 0; i < 9; i++) {
        let o = vec2f(f32(i % 3 - 1), f32(i / 3 - 1));
        let v = luma(here(f.xy + o * r).rgb);
        sum += v * (2.0 - abs(o.x)) * (2.0 - abs(o.y)) / 16.0;
        hi = max(hi, v);
        lo = min(lo, v);
    }
    let k = u.p[0].x;
    let to = clamp(l + (l - sum) * 4.0 * k, lo - 0.05 * k, hi + 0.05 * k);
    return vec4f(max(c.rgb + to - l, vec3f(0.0)), c.a);
}
