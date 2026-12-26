// Effects for edits to music. As in effects.wgsl: t0 is the picture as large as it is shown, and everything that moves
// depends only on u.time.

fn about(x: vec2f, a: f32) -> vec2f {
    return vec2f(cos(a) * x.x - sin(a) * x.y, sin(a) * x.x + cos(a) * x.y);
}

// ---- blur

// p[0] = centre, angle from sample to sample, number of samples
@fragment
fn fs_turn(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let n = u.p[0].w;
    let q = f.xy - u.p[0].xy;
    var sum = vec4f(0.0);
    for (var i = 0.0; i < n; i += 1.0) {
        sum += here(fold(u.p[0].xy + about(q, u.p[0].z * (i - (n - 1.0) * 0.5))));
    }
    return sum / n;
}

// Every colour is grown by another amount: red least, blue most. p[0] = centre, how much
@fragment
fn fs_fringe(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let q = f.xy - u.p[0].xy;
    var sum = vec4f(0.0);
    var all = vec4f(0.0);
    const N = 13;
    for (var i = 0; i < N; i++) {
        let x = f32(i) / f32(N - 1) * 2.0 - 1.0;
        let w = vec4f(max(0.0, 1.0 - 1.25 * abs(x + 0.8)), max(0.0, 1.0 - 1.25 * abs(x)), max(0.0, 1.0 - 1.25 * abs(x - 0.8)), 1.0);
        sum += w * here(fold(u.p[0].xy + q * (1.0 - u.p[0].z * x)));
        all += w;
    }
    return sum / all;
}

// ---- light

// What shines, squared. p[0].x = how bright it has to be, p[1] = a tint and how much of it
@fragment
fn fs_shining(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = max(here(f.xy), vec4f(0.0));
    let l = max(c.r, max(c.g, c.b));
    let k = smoothstep(u.p[0].x - 0.1, u.p[0].x + 0.25, l);
    let o = c.rgb * c.rgb * k;
    let t = u.p[1];
    return vec4f(mix(o, max(o.r, max(o.g, o.b)) * t.rgb * t.rgb, t.a), 0.0);
}

// Twice as large and soft: nine texels with the weights of a tent.
fn tent(t: texture_2d<f32>, x: vec2f, size: vec2f) -> vec4f {
    var sum = vec4f(0.0);
    for (var i = 0; i < 9; i++) {
        let o = vec2f(f32(i % 3 - 1), f32(i / 3 - 1));
        sum += tap(t, x + o, size) * (2.0 - abs(o.x)) * (2.0 - abs(o.y)) / 16.0;
    }
    return sum;
}

// t0: the light gathered so far, t1: the next larger step. p[0] = weight of t0, size of t1, its weight
@fragment
fn fs_gather(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return tent(t0, f.xy * 0.5, u.size) * u.p[0].x + tap(t1, f.xy, u.p[0].yz) * u.p[0].w;
}

// t1: light, smaller. p[0] = amount, texels of t1 per texel, size of t1; p[1] = its colour
@fragment
fn fs_shine(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let k = u.p[1].rgb;
    let g = tent(t1, f.xy * u.p[0].y, u.p[0].zw).rgb * k * k * u.p[0].x;
    let q = clamp(c.rgb, vec3f(0.0), vec3f(1.0));
    let l = 1.0 - exp(-g);
    // over what is there, light adds up; where nothing is, it is seen by itself
    let o = sqrt(q * q + (1.0 - q * q) * l);
    let a = c.a + (1.0 - c.a) * sqrt(max(l.r, max(l.g, l.b)));
    return vec4f(max(o, c.rgb), a);
}

// Four texels to one side, each weaker than the one before. p[0] = way, how much is left after it.
// With p[1].x = 1: the sum of t0 and t1 times p[0].x.
@fragment
fn fs_streak(@builtin(position) f: vec4f) -> @location(0) vec4f {
    if u.p[1].x > 0.5 {
        return (here(f.xy) + tap(t1, f.xy, u.size)) * u.p[0].x;
    }
    var sum = vec4f(0.0);
    var k = 1.0;
    for (var i = 0; i < 4; i++) {
        let x = f.xy + u.p[0].xy * f32(i);
        let e = clamp(min(x, u.size - x) + 0.5, vec2f(0.0), vec2f(1.0));
        sum += here(x) * k * e.x * e.y;
        k *= u.p[0].z;
    }
    return sum;
}

// How much of a line is here. p[0] = half the width, detail
@fragment
fn fs_neon(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let r = u.p[0].x;
    var v: array<vec3f, 9>;
    for (var i = 0; i < 9; i++) {
        v[i] = here(f.xy + vec2f(f32(i % 3 - 1), f32(i / 3 - 1)) * r).rgb;
    }
    let gx = v[2] + 2.0 * v[5] + v[8] - v[0] - 2.0 * v[3] - v[6];
    let gy = v[6] + 2.0 * v[7] + v[8] - v[0] - 2.0 * v[1] - v[2];
    let m = sqrt(dot(gx, gx) + dot(gy, gy));
    // dark parts have weaker edges, but they count as much
    let near = max(luma(v[4]), 0.12);
    let least = mix(1.7, 0.12, sqrt(u.p[0].y));
    let k = smoothstep(least, least * 2.6, m * mix(1.0, 0.45 / near, 0.45));
    return vec4f(k);
}

// First (p[0].z = 1) the lines, the light close to them and far around them are put into one picture,
// then that (t1) goes over t0: p[0] = amount, how much darker the picture gets; p[1] = colour
@fragment
fn fs_neon_mix(@builtin(position) f: vec4f) -> @location(0) vec4f {
    if u.p[0].z > 0.5 {
        return vec4f(here(f.xy).r, tap(t1, f.xy, u.size).r, tap(t2, f.xy, u.size).r, 1.0);
    }
    let c = here(f.xy);
    let l = tap(t1, f.xy, u.size).rgb;
    let k = u.p[1].rgb;
    let core = mix(k, vec3f(1.0), 0.65);
    let light = (core * l.r * 1.5 + k * l.g * 1.3 + k * l.b * 1.9) * u.p[0].x;
    let o = 1.0 - exp(-light);
    let under = c.rgb * (1.0 - u.p[0].y);
    return vec4f(under + o * max(c.a - under, vec3f(0.0)), c.a);
}

// p[0] = strength of a flash, factor of the exposure; p[1] = colour of the flash
@fragment
fn fs_light(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let s = u.p[0].x;
    let k = u.p[1].rgb;
    var o = c.rgb * u.p[0].y;
    // what is bright burns out first
    let burnt = c.a - (c.a - min(o, vec3f(c.a))) * (1.0 - k * s);
    o = mix(burnt, k * c.a, s * s);
    return vec4f(min(select(c.rgb * u.p[0].y, o, s > 0.0), vec3f(c.a)), c.a);
}

// p[0] = amount, speed, size; p[1] = colour
@fragment
fn fs_burn(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let short = max(min(u.p[0].z, u.p[0].w), 1.0);
    let x = (f.xy + u.at) / short;
    let half_ = 0.5 * u.p[0].zw / short;
    let t = u.time * u.p[0].y * 1.6;
    // from the sides more than from above
    let far = max(abs(x.x) / half_.x, abs(x.y) / half_.y * 0.8);
    let big = clouds(vec3f(x * 1.5 + vec2f(t * 0.35, 3.0), t * 0.8));
    let fine = clouds(vec3f(x * 5.0 - vec2f(t * 0.5, 0.0), t * 1.3 + 9.0));
    let surge = 0.12 * sin(t * 2.3) + 0.08 * sin(t * 5.1 + 1.0);
    let v = u.p[0].x * (0.62 + surge) + (far - 1.0) * 0.55 + (big - 0.5) * 1.5 + (fine - 0.5) * 0.25;
    let l = hot(v * 1.25, u.p[1].rgb) * min(u.p[0].x * 3.0, 1.0);
    let under = c.rgb * (1.0 - 0.5 * l.r);
    return vec4f(under + l * max(c.a - under, vec3f(0.0)), c.a);
}

// ---- stylize

// p[0] = amount, how far colours bleed, noise, tracking; p[1] = wobble, shorter side
@fragment
fn fs_vhs(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let bleed = u.p[0].y;
    let track = u.p[0].w;
    let wobble = u.p[1].x;
    // a tape has about 500 lines, whatever the picture has
    let line = max(u.p[1].y / 520.0, 1.0);
    let q = f.xy + u.at + u.pic * 0.5;
    let row = i32(floor(q.y / line));
    let y = q.y / u.pic.y;
    let now = i32(floor(u.time * 25.0));
    let px = u.p[1].y / 405.0;   // and about 720 points in each
    var dx = wobble * px * (2.6 * sin(y * 9.0 + u.time * 2.7) + 1.2 * sin(y * 47.0 - u.time * 7.0) + 1.6 * (rand(row, now, 1).x - 0.5));
    // a disturbed band that wanders down, and the torn lines at the bottom
    let at = fract(u.time * 0.13 + 0.35) * 1.4 - 0.2;
    let band = track * exp(-pow((y - at) / 0.035, 2.0));
    let low = track * smoothstep(0.972, 0.985, y);
    dx += band * (rand(row / 2, now, 2).x - 0.25) * 60.0 * px + low * (28.0 + 26.0 * rand(row, now, 3).x + 200.0 * (y - 0.972)) * px;
    // every now and then everything jumps
    dx += track * step(0.97, rand(now / 2, 5, 5).x) * (rand(now, 6, 6).x - 0.5) * 40.0 * px;
    let x = vec2f(f.x + dx, f.y);
    // brightness: less sharp, with a dark and a light line beside edges
    let m = here(x);
    let l1 = luma(here(x - vec2f(1.3 * px, 0.0)).rgb);
    let l2 = luma(here(x + vec2f(1.3 * px, 0.0)).rgb);
    let l3 = luma(here(x - vec2f(4.0 * px, 0.0)).rgb);
    let own = luma(m.rgb);
    var l = (own * 2.0 + l1 + l2) * 0.25;
    l += (l - l3) * 0.28;
    // colour: only a tenth as sharp, and late
    var k = vec3f(0.0);
    var all = 0.0;
    let wide = (2.0 + 17.0 * bleed) * px;
    for (var i = 0; i < 14; i++) {
        let s = (f32(i) + 0.5) / 14.0;
        let w = 1.0 - s;
        let o = here(x - vec2f((s * 1.6 - 0.35) * wide, (s - 0.3) * 3.0 * line * bleed)).rgb;
        k += w * (o - luma(o));
        all += w;
    }
    k = k / all * 1.25;
    // noise: fine in the brightness, wide patches in the colour
    let n = u.p[0].z;
    let grain = rand(i32(floor(q.x / (1.6 * px) + f32(row % 7) * 3.0)), row, now).x + rand(i32(floor(q.x / (5.0 * px))), row, now + 9).x - 1.0;
    l += grain * (0.055 + 0.16 * (band + low)) * (n + 0.8 * band + low);
    let patch_ = rand(i32(floor(q.x / (26.0 * px) + rand(row / 3, now, 4).x)), row / 3, now + 20) - 0.5;
    k += (patch_ - luma(patch_)) * 0.16 * n;
    // white dashes where the tape is worn
    let dash = rand(i32(floor(q.x / (18.0 * px) + rand(row, now, 7).x * 9.0)), row, now + 40);
    l += step(dash.x, 0.0005 * n + 0.07 * band) * (0.2 + 0.55 * dash.y) * (0.4 + 0.6 * step(0.4, fract(q.x / (18.0 * px))));
    // milky blacks, tired whites
    let o = clamp(vec3f(0.035 * m.a + l * 0.93) + k, vec3f(0.0), vec3f(m.a));
    return mix(c, vec4f(o, m.a), u.p[0].x);
}

// How dark a hair, a speck or a scratch makes this place, and how light. x in picture heights
fn dirt(x: vec2f, now: i32, amount: f32, px: f32) -> vec2f {
    var d = vec2f(0.0);
    let cell = 0.14;
    let i = vec2i(floor(x / cell));
    for (var n = 0; n < 9; n++) {
        let j = i + vec2i(n % 3 - 1, n / 3 - 1);
        let r = rand(j.x, j.y, now);
        if r.x > 0.4 * amount {
            continue;
        }
        let s = rand(j.x + 100, j.y, now);
        let q = x - (vec2f(j) + r.yz) * cell;
        var k = 0.0;
        if s.x < 0.16 {   // a piece of a curved hair
            let round_ = 0.03 + 0.06 * s.y;
            let a = s.z * 6.2832;
            let m = q - vec2f(cos(a), sin(a)) * round_;
            let along = abs(atan2(sin(atan2(m.y, m.x) - a), cos(atan2(m.y, m.x) - a)));
            k = clamp((0.0009 + px * 0.5 - abs(length(m) - round_)) / px, 0.0, 1.0) * (1.0 - smoothstep(0.8, 1.9, along));
        } else {   // a speck with a ragged edge
            let size = mix(0.0014, 0.0085, pow(s.y, 4.0));
            let ragged = 1.0 + 0.9 * (noise(vec3f(q / size * 1.3, f32(j.x * 7 + j.y))) - 0.5);
            k = clamp((size * ragged - length(q * vec2f(1.0, 0.7 + 0.6 * s.z))) / px + 0.5, 0.0, 1.0) * 0.9;
        }
        if s.y * 7.0 - floor(s.y * 7.0) < 0.6 {
            d.x = max(d.x, k);
        } else {
            d.y = max(d.y, k);
        }
    }
    return d;
}

// p[0] = dust, scratches, trembling, width
@fragment
fn fs_dust(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let now = i32(floor(u.time * 14.0));
    let high = max(min(u.pic.x, u.pic.y), 1.0);
    let r = rand(now, 3, 3);
    let shift = (r.xy - 0.5) * vec2f(0.0035, 0.007) * high * u.p[0].z;
    let c = here(fold(f.xy + shift));
    let px = 1.0 / high;
    let x = (f.xy + u.at) * px;
    var d = dirt(x, now, u.p[0].x, px);
    let more = dirt(x * 1.9 + 31.0, now + 500, u.p[0].x, px * 1.9);
    d = max(d, more * 0.8);
    // scratches stay for a while and wander a little
    for (var i = 0; i < 5; i++) {
        let long = now / (5 + 3 * i);
        let s = rand(long, i, 70);
        if s.x > 0.75 * u.p[0].y {
            continue;
        }
        let at = (s.y - 0.5) * u.p[0].w * px + (rand(now, i, 71).x - 0.5) * 0.003;
        let broken = smoothstep(0.35, 0.6, noise(vec3f(x.y * 5.0, f32(i) * 9.0, f32(now) * 0.4)));
        let k = clamp((0.0007 + px * 0.5 - abs(x.x - at)) / px, 0.0, 1.0) * broken * (0.35 + 0.5 * s.z);
        if i % 2 == 0 {
            d.y = max(d.y, k);
        } else {
            d.x = max(d.x, k);
        }
    }
    var o = c.rgb * (1.0 - 0.14 * u.p[0].z * r.z);
    o = mix(o, vec3f(0.045, 0.035, 0.03) * c.a, d.x * 0.85);
    o = mix(o, vec3f(0.96, 0.94, 0.88) * c.a, d.y * 0.85);
    return vec4f(o, c.a);
}

// p[0] = centre, amount, reach; p[1] = density, speed, distance of a corner; p[2] = colour
@fragment
fn fs_rush(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let q = f.xy - u.p[0].xy;
    let far = length(q);
    let r = far / u.p[1].z;
    let turn = atan2(q.y, q.x) / (2.0 * PI) + 0.5;
    let now = i32(floor(u.time * (6.0 + 18.0 * u.p[1].y)));
    var k = 0.0;
    for (var i = 0; i < 3; i++) {
        let n = floor(mix(40.0, 150.0, u.p[1].x) * (1.0 + 0.9 * f32(i)));
        let a = turn * n + rand(now, i, 11).x;
        let id = i32(floor(a)) % i32(n);
        let s = rand(id, now, 12 + i);
        if s.x > 0.6 {
            continue;
        }
        // thin where it ends, wide outside
        let first = mix(1.02, 0.22, u.p[0].w) + 0.42 * s.y * s.y;
        let wide = 0.44 * (0.25 + 0.75 * s.z) * smoothstep(first, first + 0.75, r) * step(first, r);
        let texels = 2.0 * PI * far / n;
        k = max(k, clamp((wide - abs(fract(a) - 0.5)) * texels + 0.5, 0.0, 1.0) * step(1e-4, wide) * smoothstep(0.0, 0.05, r - first));
    }
    k *= u.p[0].z * u.p[2].a;
    return vec4f(mix(c.rgb, u.p[2].rgb * c.a, k), c.a);
}

// t1: the picture, blurred. p[0] = amount, threshold, softness, inverted
@fragment
fn fs_impact(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let l = luma(c.rgb) / max(c.a, 1e-5);
    let around = tap(t1, f.xy, u.size);
    // half against the threshold, half against what is around it, so that shapes are left everywhere
    let x = l - mix(u.p[0].y, luma(around.rgb) / max(around.a, 1e-5), 0.45);
    var o = smoothstep(-u.p[0].z, u.p[0].z, x);
    o = mix(o, 1.0 - o, u.p[0].w);
    return vec4f(mix(c.rgb, vec3f(o) * c.a, u.p[0].x), c.a);
}

// ---- distort

// From where it was (p[0]) to where it is (p[1]): cos, sin of the turn (divided by the zoom), offset
@fragment
fn fs_shake_blur(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let q = f.xy + u.at;
    var sum = vec4f(0.0);
    const N = 24;
    let jitter = rand(i32(f.x), i32(f.y), 3).x;
    for (var i = 0; i < N; i++) {
        let m = mix(u.p[0], u.p[1], (f32(i) + jitter) / f32(N));
        let x = vec2f(m.x * q.x - m.y * q.y, m.y * q.x + m.x * q.y) + m.zw;
        sum += here(fold(x - u.at));
    }
    return sum / f32(N);
}

// p[0] = the part that is repeated, p[1] = 1 / size, shift, mirrored; p[2].xy = where t0 lies
@fragment
fn fs_tile(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let e = u.p[0];
    let wide = max(e.zw - e.xy, vec2f(1.0));
    let mid = (e.xy + e.zw) * 0.5;
    let q = (f.xy + u.at - mid) * u.p[1].x - u.p[1].yz + wide * 0.5;
    var x = q - floor(q / wide) * wide;
    if u.p[1].w > 0.5 {
        let m = q - floor(q / (2.0 * wide)) * 2.0 * wide;
        x = wide - abs(wide - m);
    }
    let to = e.xy + clamp(x, vec2f(0.5), max(wide - 0.5, vec2f(0.5))) - u.p[2].xy;
    if u.p[1].x == 1.0 {
        return here(to);
    }
    return max(resample(t0, to, u.size, vec2f(max(u.p[1].x, 1.0))), vec4f(0.0));
}

// Waves, a swirl, a liquid: p[0].x says which. What the other numbers are is written beside each.
@fragment
fn fs_bend(@builtin(position) f: vec4f) -> @location(0) vec4f {
    var x = f.xy;
    let p = u.p[0];
    if p.x < 0.5 {   // height, 2 PI / length, how far they have run; p[1] = direction
        let way = u.p[1].xy;
        x += vec2f(-way.y, way.x) * p.y * sin(dot(f.xy + u.at, way) * p.z - p.w);
    } else if p.x < 1.5 {   // turn, radius; p[1] = centre
        let q = f.xy - u.p[1].xy;
        let k = max(1.0 - length(q) / p.z, 0.0);
        x = u.p[1].xy + about(q, -p.y * k * k * (3.0 - 2.0 * k));
    } else {   // how far, 1 / size, time
        let q = (f.xy + u.at) * p.z * 1.6;
        let a = vec2f(noise(vec3f(q, p.w)), noise(vec3f(q + 40.0, p.w + 7.0)));
        let b = vec2f(noise(vec3f(q * 2.1 + 80.0, p.w * 1.6)), noise(vec3f(q * 2.1 + 120.0, p.w * 1.6 + 5.0)));
        x += ((a - 0.5) * 1.4 + (b - 0.5) * 0.5) * p.y;
    }
    return max(resample(t0, fold(x), u.size, vec2f(1.0)), vec4f(0.0));
}

// p[0] = centre, angle of half a slice, turn; p[1].x = 1 / zoom
@fragment
fn fs_kaleido(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let q = (f.xy - u.p[0].xy) * u.p[1].x;
    let w = u.p[0].z;
    let a = atan2(q.y, q.x) - u.p[0].w;
    let m = abs(a - floor(a / (2.0 * w)) * 2.0 * w - w);
    let way = m;
    let x = u.p[0].xy + length(q) * vec2f(cos(way), sin(way));
    return max(resample(t0, fold(x), u.size, vec2f(max(u.p[1].x, 1.0))), vec4f(0.0));
}

// ---- around cut-out pictures

const NONE = 9000.0;

// The way to the nearest texel of the picture, and how much of that texel it covers.
@fragment
fn fs_seed(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = here(f.xy).a;
    return select(vec4f(NONE, NONE, 0.0, 0.0), vec4f(0.0, 0.0, a, 0.0), a >= 0.5);
}

// p[0].x = how far to look: the nearest that any neighbour knows
@fragment
fn fs_flood(@builtin(position) f: vec4f) -> @location(0) vec4f {
    var best = textureLoad(t0, vec2i(f.xy), 0);
    var least = dot(best.xy, best.xy);
    let last = vec2i(u.size) - 1;
    for (var i = 0; i < 9; i++) {
        let o = vec2i(i % 3 - 1, i / 3 - 1) * i32(u.p[0].x);
        let at = vec2i(f.xy) + o;
        if i == 4 || any(at < vec2i(0)) || any(at > last) {
            continue;
        }
        let s = textureLoad(t0, at, 0);
        if s.x >= NONE * 0.9 {
            continue;
        }
        let way = s.xy + vec2f(o);
        let d = dot(way, way);
        if d < least {
            least = d;
            best = vec4f(way, s.z, 0.0);
        }
    }
    return best;
}

// t1: the way to the picture. p[0] = width, softness, strength and size of the glow; p[1] = colour
@fragment
fn fs_sticker(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = here(f.xy);
    let s = textureLoad(t1, vec2i(f.xy), 0);
    if s.x >= NONE * 0.9 {
        return c;
    }
    let d = length(s.xy) - (s.z - 0.5);
    let wide = u.p[0].x;
    let line = clamp(wide - d + 0.5, 0.0, 1.0) * (1.0 - smoothstep(wide * (1.0 - u.p[0].y), wide + 0.51, d) * step(1e-3, u.p[0].y)) * step(0.01, wide);
    let x = max(d - wide * (1.0 - 0.5 * u.p[0].y), 0.0) / max(u.p[0].w, 1.0);
    let glow = 1.0 - exp(-u.p[0].z * 1.7 * exp(-3.2 * x) * (1.0 - smoothstep(0.4, 1.0, x)));
    let k = max(line, glow) * u.p[1].a * (1.0 - c.a);
    return c + vec4f(u.p[1].rgb * k, k);
}
