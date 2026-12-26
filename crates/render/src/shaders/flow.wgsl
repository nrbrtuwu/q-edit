// Optical flow: where everything in one picture is in the next one, and what is made of it.
//
// The two pictures lie one above the other in the same texture, the first on top, so every pass works both ways at once:
// from the first to the second and back. "Side" says which of them a texel belongs to. Movement is in texels of the level.
struct Numbers {
    size: vec2f,    // of one of the two pictures at this level
    base: vec2f,    // the same of what is read
    p: array<vec4f, 15>,
}
@group(0) @binding(0) var<uniform> u: Numbers;
@group(0) @binding(5) var t3: texture_2d<f32>;
@group(0) @binding(6) var t4: texture_2d<f32>;
@group(0) @binding(7) var t5: texture_2d<f32>;
@group(0) @binding(8) var t6: texture_2d<f32>;
@group(0) @binding(9) var t7: texture_2d<f32>;
@group(0) @binding(10) var t8: texture_2d<f32>;
@group(0) @binding(11) var t9: texture_2d<f32>;

@vertex
fn vs_all(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}

struct At {
    x: vec2f,
    side: f32,
}

fn at(f: vec4f) -> At {
    let side = step(u.size.y, f.y);
    return At(vec2f(f.x, f.y - side * u.size.y), side);
}

// Between texels; beyond the edge of a picture its edge goes on.
fn read(t: texture_2d<f32>, x: vec2f, side: f32, size: vec2f) -> vec4f {
    let q = clamp(x, vec2f(0.5), size - 0.5);
    return textureSampleLevel(t, smp, vec2f(q.x, q.y + side * size.y) / vec2f(size.x, 2.0 * size.y), 0.0);
}

fn one(t: texture_2d<f32>, p: vec2i, side: f32, size: vec2f) -> vec4f {
    let s = vec2i(size);
    let q = clamp(p, vec2i(0), s - 1);
    return textureLoad(t, vec2i(q.x, q.y + i32(side) * s.y), 0);
}

fn within(x: vec2f, size: vec2f) -> f32 {
    let e = clamp(min(x, size - x) + 0.5, vec2f(0.0), vec2f(1.0));
    return e.x * e.y;
}

// ---- the pictures, smaller and smaller

fn from_yuv(y: f32, c: vec2f) -> vec3f {
    let l = (y * 255.0 - 16.0) / 219.0;
    let p = (c * 255.0 - 128.0) / 224.0;
    return vec3f(l + 1.5748 * p.y, l - 0.1873243 * p.x - 0.4681243 * p.y, l + 1.8556 * p.x);
}

// Brightness and two differences of colour. p[0] = first row, 1 when it is YUV
@fragment
fn fs_take(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let k = u.base / u.size;
    let x0 = vec2f(f.x, f.y - u.p[0].x) * k;
    let n = max(vec2i(round(k)), vec2i(1));
    let wide = select(vec2f(1.0), vec2f(1.5), k > vec2f(1.1));
    var sum = vec3f(0.0);
    for (var j = 0; j < n.y; j++) {
        for (var i = 0; i < n.x; i++) {
            let x = x0 + ((vec2f(f32(i), f32(j)) + 0.5) / vec2f(n) - 0.5) * k * wide;
            if u.p[0].y > 0.5 {
                let size = vec2f(textureDimensions(t1));
                let c = x * 0.5 + vec2f(0.25, 0.0);
                sum += vec3f(tap(t0, x, u.base).r, tap(t1, c, size).r, tap(t2, c, size).r);
            } else {
                let c = tap(t0, x, u.base).rgb;
                let l = luma(c);
                sum += vec3f((l * 219.0 + 16.0) / 255.0, 0.5 + 0.4734 * (c.b - l), 0.5 + 0.5578 * (c.r - l));
            }
        }
    }
    let c = sum / f32(n.x * n.y);
    return vec4f((c.x * 255.0 - 16.0) / 219.0, (c.yz * 255.0 - 128.0) / 224.0, 1.0);
}

@fragment
fn fs_shrink(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let x = a.x * u.base / u.size;
    var sum = vec4f(0.0);
    for (var i = 0; i < 4; i++) {
        let o = vec2f(f32(i & 1), f32(i >> 1u)) * 1.5 - 0.75;
        sum += read(t0, x + o, a.side, u.base);
    }
    return sum * 0.25;
}

// w = the brightness compared with what is around it, in units of how much it changes there: the same in light and in
// shade, and whatever a flash does to the whole picture.
@fragment
fn fs_features(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let c = one(t0, vec2i(a.x), a.side, u.size);
    var m = 0.0;
    var s = 0.0;
    for (var i = 0; i < 9; i++) {
        let v = read(t0, a.x + (vec2f(f32(i % 3), f32(i / 3)) - 1.0) * 1.7, a.side, u.size).x;
        m += v / 9.0;
        s += v * v / 9.0;
    }
    let n = (c.x - m) / sqrt(max(s - m * m, 0.0) + 0.012 * 0.012);
    return vec4f(c.xyz, clamp(n, -2.0, 2.0));
}

// ---- finding pieces again

var<private> own: array<vec4f, 13>;
var<private> own_w: array<f32, 13>;

// Every other texel of 5 x 5.
fn offset(i: i32) -> vec2i {
    let k = 2 * i;
    return vec2i(k % 5 - 2, k / 5 - 2);
}

fn differ(a: vec4f, b: vec4f) -> f32 {
    let d = abs(a - b);
    return min(d.x + d.y + d.z, 0.25) + 0.06 * min(d.w, 1.5);
}

// The surroundings of a texel; what has its colour counts most, being part of the same thing.
fn look(p: vec2i, side: f32) {
    let c = one(t0, p, side, u.size);
    var all = 0.0;
    for (var i = 0; i < 13; i++) {
        let o = offset(i);
        let v = one(t0, p + o, side, u.size);
        let d = abs(v - c);
        own[i] = v;
        own_w[i] = exp(-(d.x + d.y + d.z) * 10.0 - 0.12 * f32(o.x * o.x + o.y * o.y));
        all += own_w[i];
    }
    for (var i = 0; i < 13; i++) {
        own_w[i] /= all;
    }
}

// How different the other picture is there, moved by w. What lies outside of it can't be judged.
fn cost(a: At, w: vec2f) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < 13; i++) {
        let y = a.x + vec2f(offset(i)) + w;
        let d = differ(own[i], read(t0, y, 1.0 - a.side, u.size));
        sum += own_w[i] * mix(0.07, d, within(y, u.size));
    }
    return sum;
}

// The smallest level: everywhere within p[0].x texels.
@fragment
fn fs_search(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    look(vec2i(a.x), a.side);
    let r = i32(u.p[0].x);
    var best = vec2f(0.0);
    var least = cost(a, best);
    for (var j = -r; j <= r; j++) {
        for (var i = -r; i <= r; i++) {
            let w = vec2f(f32(i), f32(j));
            let c = cost(a, w) + 0.0015 * length(w);
            if c < least {
                least = c;
                best = w;
            }
        }
    }
    return vec4f(best, least, 0.0);
}

// The movement of the level before, or that of a place nearby where it fits better: so edges get sharper from level to
// level, and small things that move differently are found. p[0] = first step of the search around it, how much a
// different movement costs
@fragment
fn fs_match(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    look(vec2i(a.x), a.side);
    let k = u.size / u.base;
    let x = a.x / k;
    let before = read(t1, x, a.side, u.base);
    let smooth_ = before.xy * k;
    // what is hidden stays with its surroundings
    let stay = u.p[0].y * (1.0 + u.p[0].z * (1.0 - before.z));
    var best = smooth_;
    var least = cost(a, best);
    for (var i = 0; i < 15; i++) {
        var w = vec2f(0.0);
        if i < 9 {
            w = one(t1, vec2i(floor(x)) + vec2i(i % 3 - 1, i / 3 - 1), a.side, u.base).xy * k;
        } else if i < 13 {
            let o = vec2i((i & 1) * 6 - 3, (i >> 1u & 1) * 6 - 3);
            w = one(t1, vec2i(floor(x)) + o, a.side, u.base).xy * k;
        } else if i == 13 {
            // where the other picture says that it comes from
            w = -read(t1, (a.x + smooth_) / k, 1.0 - a.side, u.base).xy * k;
        }
        let c = cost(a, w) + stay * min(length(w - smooth_), 6.0);
        if c < least {
            least = c;
            best = w;
        }
    }
    var step_ = u.p[0].x;
    for (var n = 0; n < 2 && step_ > 0.0; n++) {
        let mid = best;
        for (var i = 0; i < 9; i++) {
            if i == 4 {
                continue;
            }
            let w = mid + (vec2f(f32(i % 3), f32(i / 3)) - 1.0) * step_;
            let c = cost(a, w) + stay * min(length(w - smooth_), 6.0);
            if c < least {
                least = c;
                best = w;
            }
        }
        step_ *= 0.5;
    }
    return vec4f(best, least, 0.0);
}

// ---- making it exact and even: colours should stay the same along the movement, and neighbours move alike unless there is
// an edge between them. Solved for small changes, several times.

struct Two {
    @location(0) a: vec4f,
    @location(1) b: vec4f,
}

// t0 = features, t1 = movement. a = the equations' matrix (xx, xy, yy) and the right side's x, b = its y, how much a texel
// has to do with the one to the right and the one below
@fragment
fn fs_data(@builtin(position) f: vec4f) -> Two {
    let a = at(f);
    let p = vec2i(a.x);
    let other = 1.0 - a.side;
    let w = one(t1, p, a.side, u.size).xy;
    let y = a.x + w;
    let c = one(t0, p, a.side, u.size);
    let right = one(t0, p + vec2i(1, 0), a.side, u.size);
    let below = one(t0, p + vec2i(0, 1), a.side, u.size);
    let own_x = right - one(t0, p - vec2i(1, 0), a.side, u.size);
    let own_y = below - one(t0, p - vec2i(0, 1), a.side, u.size);
    let ex = vec2f(1.0, 0.0);
    let ey = vec2f(0.0, 1.0);
    let far_x = read(t0, y + ex, other, u.size) - read(t0, y - ex, other, u.size);
    let far_y = read(t0, y + ey, other, u.size) - read(t0, y - ey, other, u.size);
    let gx = 0.25 * (own_x + far_x);
    let gy = 0.25 * (own_y + far_y);
    let diff = read(t0, y, other, u.size) - c;
    // in texels: how far it is off, as far as the gradients can tell
    let scale = 1.0 / (gx * gx + gy * gy + vec4f(1.6e-4, 1.6e-4, 1.6e-4, 0.09));
    let k = vec4f(1.0, 0.6, 0.6, 0.6) * scale / sqrt(scale * diff * diff + u.p[0].z);
    // what is hidden in the other picture says nothing
    let back = read(t1, y, other, u.size).xy;
    let e = w + back;
    let near = 0.5 + 0.01 * (dot(w, w) + dot(back, back));
    let sure = within(y, u.size) * max(1.0 / (1.0 + dot(e, e) / near), u.p[0].w);
    let rd = abs(right - c);
    let bd = abs(below - c);
    var o: Two;
    o.a = vec4f(dot(k, gx * gx), dot(k, gx * gy), dot(k, gy * gy), dot(k, gx * diff)) * sure;
    o.b = vec4f(
        dot(k, gy * diff) * sure,
        u.p[0].y + (1.0 - u.p[0].y) * exp(-(rd.x + rd.y + rd.z) * u.p[0].x),
        u.p[0].y + (1.0 - u.p[0].y) * exp(-(bd.x + bd.y + bd.z) * u.p[0].x),
        0.0,
    );
    return o;
}

fn pull(w: vec2f, n: vec2f, g: f32) -> vec3f {
    let d = n - w;
    let k = g / sqrt(dot(d, d) + u.p[0].w);
    return vec3f(n * k, k);
}

// Every other texel in turn, a bit further than its neighbours say (successive over-relaxation).
// t0 = movement so far, t1 = where it began, t2, t3 = the equations; p[0] = weight of the neighbours, how far, whose turn
@fragment
fn fs_solve(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let p = vec2i(a.x);
    let w = textureLoad(t0, vec2i(f.xy), 0);
    if ((p.x + p.y) & 1) != i32(u.p[0].z) {
        return w;
    }
    let base = textureLoad(t1, vec2i(f.xy), 0).xy;
    let m = textureLoad(t2, vec2i(f.xy), 0);
    let n = textureLoad(t3, vec2i(f.xy), 0);
    let size = vec2i(u.size);
    let ex = vec2i(1, 0);
    let ey = vec2i(0, 1);
    var s = vec3f(0.0);
    if p.x + 1 < size.x {
        s += pull(w.xy, one(t0, p + ex, a.side, u.size).xy, n.y);
    }
    if p.y + 1 < size.y {
        s += pull(w.xy, one(t0, p + ey, a.side, u.size).xy, n.z);
    }
    if p.x > 0 {
        s += pull(w.xy, one(t0, p - ex, a.side, u.size).xy, one(t3, p - ex, a.side, u.size).y);
    }
    if p.y > 0 {
        s += pull(w.xy, one(t0, p - ey, a.side, u.size).xy, one(t3, p - ey, a.side, u.size).z);
    }
    s *= u.p[0].x;
    let r = s.xy - s.z * base - vec2f(m.w, n.x);
    let xx = m.x + s.z + 1e-6;
    let yy = m.z + s.z + 1e-6;
    let d = vec2f(yy * r.x - m.y * r.y, xx * r.y - m.y * r.x) / max(xx * yy - m.y * m.y, 1e-12);
    let most = 2.0;
    let to = base + d * min(1.0, most / max(length(d), 1e-6));
    return vec4f(w.xy + (to - w.xy) * u.p[0].y, w.zw);
}

// The neighbours' movement that is closest to all the others: drops outliers, keeps edges. t0 = movement, t1 = features
@fragment
fn fs_median(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let p = vec2i(a.x);
    let c = one(t1, p, a.side, u.size);
    var w: array<vec2f, 9>;
    var k: array<f32, 9>;
    for (var i = 0; i < 9; i++) {
        let q = p + vec2i(i % 3 - 1, i / 3 - 1) * i32(u.p[0].x);
        w[i] = one(t0, q, a.side, u.size).xy;
        let d = abs(one(t1, q, a.side, u.size) - c);
        k[i] = exp(-(d.x + d.y + d.z) * 12.0);
    }
    var best = w[4];
    var least = 1e9;
    for (var j = 0; j < 9; j++) {
        var sum = 0.0;
        for (var i = 0; i < 9; i++) {
            sum += k[i] * length(w[j] - w[i]);
        }
        sum += select(0.02, 0.0, j == 4);
        if sum < least {
            least = sum;
            best = w[j];
        }
    }
    return vec4f(best, 0.0, 0.0);
}

// ---- what is known in the end: movement, how sure it is that this is seen in the other picture too, how different it is
@fragment
fn fs_check(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let p = vec2i(a.x);
    let w = one(t1, p, a.side, u.size).xy;
    let y = a.x + w;
    let back = read(t1, y, 1.0 - a.side, u.size).xy;
    let near = 0.7 + 0.04 * length(w);
    let seen = within(y, u.size) * (1.0 - smoothstep(near, 3.0 * near, length(w + back)));
    look(p, a.side);
    return vec4f(w, seen, smoothstep(0.04, 0.12, cost(a, w)));
}

// What isn't seen in the other picture can't be found there: it moves like what is next to it, on the side where no edge
// is in between. That is what lies behind, not what comes over it. t0 = features, t1 = checked movement
@fragment
fn fs_mend(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = at(f);
    let p = vec2i(a.x);
    let was = one(t1, p, a.side, u.size);
    if was.z >= 0.5 {
        return was;
    }
    let c = one(t0, p, a.side, u.size).xyz;
    var ways: array<vec3f, 12>;
    var best = vec3f(was.xy, 1e9);
    for (var d = 0; d < 12; d++) {
        let turn = f32(d) * PI / 6.0;
        let dir = vec2f(cos(turn), sin(turn));
        var last = c;
        var sum = 0.0;
        ways[d] = vec3f(0.0, 0.0, 1e9);
        var r = 0.0;
        for (var i = 0; i < 11; i++) {
            r = ceil(r * 1.35 + 0.8);
            let q = p + vec2i(round(dir * r));
            if any(q < vec2i(0)) || any(q >= vec2i(u.size)) {
                break;
            }
            let v = one(t0, q, a.side, u.size).xyz;
            let e = abs(v - last);
            sum += max(e.x + e.y + e.z - 0.01, 0.0);
            last = v;
            let w = one(t1, q, a.side, u.size);
            if w.z >= 0.5 {
                ways[d] = vec3f(w.xy, sum + 0.004 * r);
                break;
            }
        }
        if ways[d].z < best.z {
            best = ways[d];
        }
    }
    if best.z > 1e8 {
        return was;
    }
    var sum = vec3f(0.0);
    for (var d = 0; d < 12; d++) {
        let w = ways[d];
        if w.z < 1e8 && length(w.xy - best.xy) < 1.0 + 0.1 * length(best.xy) {
            sum += vec3f(w.xy, 1.0) * exp(-40.0 * w.z);
        }
    }
    let to = select(best.xy, sum.xy / sum.z, sum.z > 1e-6);
    return vec4f(to, was.zw);
}

// The mean of an area.
@fragment
fn fs_mean(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let k = u.base / u.size;
    var sum = vec4f(0.0);
    for (var i = 0; i < 16; i++) {
        let x = (f.xy - 0.5 + (vec2f(f32(i % 4), f32(i / 4)) + 0.5) / 4.0) * k;
        sum += tap(t0, x, u.base);
    }
    return sum / 16.0;
}

// ---- the movement as it is at a moment in between: every piece of both pictures is laid where it is then. t0 = checked
// movement; p[0] = moment, distance of the pieces, how many there are across and down

struct Piece {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) w: vec2f,
    @location(1) @interpolate(flat) side: f32,
}

@vertex
fn vs_splat(@builtin(vertex_index) i: u32, @builtin(instance_index) n: u32) -> Piece {
    let across = u32(u.p[0].z);
    let all = across * u32(u.p[0].w);
    let side = f32(n / all);
    let c = n % all;
    let p = (vec2f(f32(c % across), f32(c / across)) + 0.5) * u.p[0].y;
    let w = one(t0, vec2i(p), side, u.size).xy;
    let way = mix(u.p[0].x, 1.0 - u.p[0].x, side);
    let corner = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    let x = (p + w * way + corner * (0.8 * u.p[0].y + 0.5)) / u.size;
    return Piece(vec4f(x.x * 2.0 - 1.0, 1.0 - x.y * 2.0, 0.5, 1.0), w, side);
}

struct Deep {
    @location(0) c: vec4f,
    @builtin(frag_depth) z: f32,
}

// Where exactly the texel that is here now comes from. What is seen in both pictures wins over what is hidden in one.
@fragment
fn fs_splat(v: Piece) -> Deep {
    let x = v.pos.xy;
    let way = mix(u.p[0].x, 1.0 - u.p[0].x, v.side);
    var q = x - way * v.w;
    var c = read(t0, q, v.side, u.size);
    for (var i = 0; i < 2; i++) {
        q = x - way * c.xy;
        c = read(t0, q, v.side, u.size);
    }
    let off = length(q + way * c.xy - x);
    if length(c.xy - v.w) > 1.5 + 0.1 * length(v.w) || off > 1.0 || within(q, u.size) < 0.5 {
        discard;
    }
    let sign_ = 1.0 - 2.0 * v.side;
    return Deep(vec4f(c.xy * sign_, c.z, v.side), 0.9 - 0.5 * c.z + 0.3 * c.w + 0.02 * way);
}

// Under it, for holes: what both pictures say about this place.
@fragment
fn fs_under(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let a = read(t0, f.xy, 0.0, u.size);
    let b = read(t0, f.xy, 1.0, u.size);
    let k = clamp((1.0 - u.p[0].x) * (a.z + 0.05), 0.0, 1.0);
    let l = clamp(u.p[0].x * (b.z + 0.05), 0.0, 1.0);
    return vec4f((a.xy * k - b.xy * l) / (k + l), 0.0, 0.5);
}

// Single wrong pieces are dropped.
@fragment
fn fs_tidy(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let p = vec2i(f.xy);
    let last = vec2i(u.size) - 1;
    var w: array<vec4f, 9>;
    for (var i = 0; i < 9; i++) {
        w[i] = textureLoad(t0, clamp(p + vec2i(i % 3 - 1, i / 3 - 1), vec2i(0), last), 0);
    }
    var best = w[4];
    var least = 1e9;
    for (var j = 0; j < 9; j++) {
        var sum = select(0.05, 0.0, j == 4);
        for (var i = 0; i < 9; i++) {
            sum += (0.1 + w[i].z) * min(length(w[j].xy - w[i].xy), 8.0);
        }
        if sum < least {
            least = sum;
            best = w[j];
        }
    }
    return best;
}

// ---- pictures in between. t0, t1, t2 = the first picture, t3, t4, t5 = the second, t6 = movement at that moment,
// t7 = checked movement, t8 = its mean, t9 = the means of large areas; p[0] = moment, 1 when they are YUV. `size` = that of a picture, `base` = of the movement

fn colour0(x: vec2f) -> vec4f {
    if u.p[0].y > 0.5 {
        let size = vec2f(textureDimensions(t1));
        let c = x * 0.5 + vec2f(0.25, 0.0);
        let y = resample(t0, x, u.size, vec2f(1.0)).r;
        return vec4f(from_yuv(y, vec2f(tap(t1, c, size).r, tap(t2, c, size).r)), 1.0);
    }
    return max(resample(t0, x, u.size, vec2f(1.0)), vec4f(0.0));
}
fn colour1(x: vec2f) -> vec4f {
    if u.p[0].y > 0.5 {
        let size = vec2f(textureDimensions(t4));
        let c = x * 0.5 + vec2f(0.25, 0.0);
        let y = resample(t3, x, u.size, vec2f(1.0)).r;
        return vec4f(from_yuv(y, vec2f(tap(t4, c, size).r, tap(t5, c, size).r)), 1.0);
    }
    return max(resample(t3, x, u.size, vec2f(1.0)), vec4f(0.0));
}

@fragment
fn fs_fade(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return mix(colour0(f.xy), colour1(f.xy), u.p[0].x);
}

fn light0(x: vec2f) -> vec3f {
    if u.p[0].y > 0.5 {
        let c = x * 0.5 + vec2f(0.25, 0.0);
        let size = vec2f(textureDimensions(t1));
        return vec3f(tap(t0, x, u.size).r, tap(t1, c, size).r, tap(t2, c, size).r);
    }
    return tap(t0, x, u.size).rgb;
}
fn light1(x: vec2f) -> vec3f {
    if u.p[0].y > 0.5 {
        let c = x * 0.5 + vec2f(0.25, 0.0);
        let size = vec2f(textureDimensions(t4));
        return vec3f(tap(t3, x, u.size).r, tap(t4, c, size).r, tap(t5, c, size).r);
    }
    return tap(t3, x, u.size).rgb;
}

// Whether the first and the second picture show there what moves by w (in texels of the flow).
fn seen(x: vec2f, w: vec2f, k: vec2f, s: f32) -> vec2f {
    let a = x / k - s * w;
    let b = x / k + (1.0 - s) * w;
    let near = 0.8 + 0.06 * length(w);
    let da = length(read(t7, a, 0.0, u.base).xy - w);
    let db = length(read(t7, b, 1.0, u.base).xy + w);
    return vec2f(
        (1.0 - smoothstep(near, 2.5 * near, da)) * within(a, u.base),
        (1.0 - smoothstep(near, 2.5 * near, db)) * within(b, u.base),
    );
}

fn unlike(x: vec2f, w: vec2f, k: vec2f, s: f32) -> f32 {
    let a = x - s * w * k;
    let b = x + (1.0 - s) * w * k;
    var sum = 0.0;
    for (var i = 0; i < 5; i++) {
        let o = vec2f(f32(i % 2) * 2.0 - 1.0, f32(i / 2) * 2.0 - 1.0) * select(1.2, 0.0, i == 4);
        let d = abs(light0(a + o) - light1(b + o));
        sum += min(d.x + d.y + d.z, 0.3);
    }
    return sum / 5.0;
}

@fragment
fn fs_between(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let s = u.p[0].x;
    let k = u.size / u.base;
    let mean = textureLoad(t8, vec2i(0), 0);
    //DEBUG
    if u.p[0].w > 0.5 {
        let q = x / k;
        let mode = i32(u.p[0].w);
        var c = vec4f(0.0);
        if mode == 1 { c = tap(t6, q, u.base); }
        if mode == 2 { c = read(t7, q, 0.0, u.base); }
        if mode == 3 { c = read(t7, q, 1.0, u.base); }
        return vec4f(0.5 + c.x * 0.006, 0.5 + c.y * 0.006, c.z, 1.0);
    }
    //END
    // two pictures that have nothing to do with each other: a cut
    if mean.w > u.p[0].z {
        return select(colour1(x), colour0(x), vec4<bool>(s < 0.5));
    }
    let m = x / k;
    var w = tap(t6, m, u.base).xy;
    var side = textureLoad(t6, vec2i(m), 0).w;
    var vis = seen(x, w, k, s);
    var least = mix(0.05, unlike(x, w, k, s), vis.x * vis.y);
    least = least * 0.85 - 0.004 + 0.06 * (1.0 - max(vis.x, vis.y));
    for (var i = 0; i < 8; i++) {
        let far = select(1.5, 3.0, i > 3);
        let o = select(vec2f(f32(i % 2) * 2.0 - 1.0, f32(i / 2 % 2) * 2.0 - 1.0) * far, vec2f(f32(i & 1), 1.0 - f32(i & 1)) * f32((i & 2) - 1) * 3.0, i > 3);
        let there = textureLoad(t6, clamp(vec2i(m + o), vec2i(0), vec2i(u.base) - 1), 0);
        let v = there.xy;
        if length(v - w) < 0.3 {
            continue;
        }
        let q = seen(x, v, k, s);
        let c = mix(0.05, unlike(x, v, k, s), q.x * q.y) + 0.06 * (1.0 - max(q.x, q.y));
        if c < least {
            least = c;
            w = v;
            vis = q;
            side = there.w;
        }
    }
    let a = colour0(x - s * w * k);
    let b = colour1(x + (1.0 - s) * w * k);
    let wa = (1.0 - s) * vis.x + 1e-3 * (1.0 - side);
    let wb = s * vis.y + 1e-3 * side;
    let moved = (a * wa + b * wb) / (wa + wb);
    // Where hardly anything of one picture is found in the other, pieces would only make a mess.
    let area = u.base / 64.0;
    let known = min(read(t9, m / 64.0, 0.0, area).z, read(t9, m / 64.0, 1.0, area).z);
    let sure = max(smoothstep(0.1, 0.5, max(vis.x, vis.y)), smoothstep(0.1, 0.3, known));
    if sure >= 1.0 {
        return moved;
    }
    return mix(mix(colour0(x), colour1(x), s), moved, sure);
}

// ---- motion blur along the movement in the picture. p[0] = moment, YUV, -, p[1] = half the way in texels of the flow

// The longest movement of a tile, and the movement of what gets hidden there, which is behind the rest.
@fragment
fn fs_tiles(@builtin(position) f: vec4f) -> Two {
    let k = u.base / u.size;
    let n = vec2i(ceil(k * 0.5));
    var most = vec2f(0.0);
    var long = 0.0;
    var hid = vec3f(0.0);
    for (var j = 0; j < n.y; j++) {
        for (var i = 0; i < n.x; i++) {
            let x = (f.xy - 0.5 + (vec2f(f32(i), f32(j)) + 0.5) / vec2f(n)) * k;
            let w = tap(t0, x, u.base).xy;
            let l = dot(w, w);
            if l > long {
                long = l;
                most = w;
            }
            let a = read(t1, x, 0.0, u.base);
            let b = read(t1, x, 1.0, u.base);
            hid += vec3f(a.xy, 1.0) * (1.0 - a.z) + vec3f(-b.xy, 1.0) * (1.0 - b.z);
        }
    }
    return Two(vec4f(most, 0.0, 1.0), vec4f(hid / f32(n.x * n.y), 1.0));
}

@fragment
fn fs_spread(@builtin(position) f: vec4f) -> Two {
    let p = vec2i(f.xy);
    let last = vec2i(u.size) - 1;
    var most = vec4f(0.0);
    var hid = vec4f(0.0);
    for (var i = 0; i < 9; i++) {
        let q = clamp(p + vec2i(i % 3 - 1, i / 3 - 1), vec2i(0), last);
        let w = textureLoad(t0, q, 0);
        if dot(w.xy, w.xy) > dot(most.xy, most.xy) {
            most = w;
        }
        hid += textureLoad(t1, q, 0) / 9.0;
    }
    return Two(most, hid);
}

// t0 = the picture, t1 = movement at this moment, t2, t3 = tiles
@fragment
fn fs_smear(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let k = u.size / u.base;
    let half = u.p[1].x;
    let noise = fract(52.9829189 * fract(dot(f.xy, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let tile = x / k / u.p[1].y;
    let size = u.p[1].zw;
    let c = textureLoad(t0, vec2i(x), 0);
    let most = tap(t2, tile + noise * 0.5, size).xy * half * k;
    let long = length(most);
    if long < 0.4 {
        return c;
    }
    // along its own way: what passes here while the shutter is open
    let v = tap(t1, x / k, u.base).xy * half * k;
    var sum = c;
    let n = clamp(ceil(length(v) * 1.2), 0.0, 32.0);
    if length(v) > 0.3 {
        sum = vec4f(0.0);
        for (var i = 0.0; i < n; i += 1.0) {
            sum += tap(t0, x + v * ((i + 0.5 + noise) / n * 2.0 - 1.0), u.size);
        }
        sum /= n;
    }
    // something in front that is faster comes over it
    let hid = tap(t3, tile, size);
    let behind = hid.xy / max(hid.z, 1e-4) * half * k;
    let known = smoothstep(0.002, 0.02, hid.z);
    let front = mix(1.0, smoothstep(-0.5, 1.0, (distance(most, behind) - distance(v, behind)) / (0.15 * long + 0.5)), known);
    var over = vec4f(0.0);
    var hits = 0.0;
    let m = clamp(ceil(long * 0.8), 4.0, 24.0);
    if front > 0.0 && distance(v, most) > 0.2 * long {
        for (var i = 0.0; i < m; i += 1.0) {
            let d = most * ((i + 0.5 + noise) / m * 2.0 - 1.0);
            let w = tap(t1, (x + d) / k, u.base).xy * half * k;
            // it reaches here, and isn't what is here
            let hit = clamp(length(w) - length(d) + 1.0, 0.0, 1.0) * smoothstep(0.3, 0.6, distance(w, v) / long);
            over += hit * tap(t0, x + d, u.size);
            hits += hit;
        }
        let share = hits / m * front;
        return mix(sum, over / max(hits, 1e-4), share);
    }
    return sum;
}

// ---- motion blur of what is moved in the editor

// The canvas t0 in every place it has while the shutter is open. p[0] = how many are taken, noise, opacity; then eight
// times six numbers: from the output to the canvas
fn number(i: u32) -> f32 {
    return u.p[1u + (i >> 2u)][i & 3u];
}

@fragment
fn fs_trail(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let n = u.p[0].x;
    let noise = (fract(52.9829189 * fract(dot(f.xy, vec2f(0.06711056, 0.00583715)))) - 0.5) * u.p[0].y;
    var sum = vec4f(0.0);
    for (var i = 0.0; i < n; i += 1.0) {
        let s = clamp((i + 0.5 + noise) / n, 0.0, 1.0) * 6.9999;
        let j = u32(s) * 6u;
        let q = s - floor(s);
        let x = vec2f(
            mix(number(j), number(j + 6u), q) * f.x + mix(number(j + 1u), number(j + 7u), q) * f.y + mix(number(j + 2u), number(j + 8u), q),
            mix(number(j + 3u), number(j + 9u), q) * f.x + mix(number(j + 4u), number(j + 10u), q) * f.y + mix(number(j + 5u), number(j + 11u), q),
        );
        let e = within(x, u.size);
        if e > 0.0 {
            sum += tap(t0, x, u.size) * e;
        }
    }
    return sum / n * u.p[0].z;
}

// For means of several pictures.
@fragment
fn fs_sum(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return textureLoad(t0, vec2i(f.xy), 0) * u.p[0].x;
}

@fragment
fn fs_keep(@builtin(position) f: vec4f) -> @location(0) vec4f {
    return textureLoad(t0, vec2i(f.xy), 0);
}
