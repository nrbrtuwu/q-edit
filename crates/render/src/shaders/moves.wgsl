// Transitions for cuts on the beat. t0: the clip before, t1: the next one. p[0] = progress, which one, direction,
// p[1].xy = 1 when the clip fills the frame, p[2] and p[3] = see moves.rs

fn mixed(a: vec4f, b: vec4f, m: f32) -> vec4f {
    return a * (1.0 - m) + b * m;
}

// 0 below, 1 above, soft in between, and exactly 0 at p = 0 and 1 at p = 1; `at` goes from 0 to 1
fn reached(p: f32, at: f32, soft: f32) -> f32 {
    let x = clamp((p * (1.0 + soft) - clamp(at, 0.0, 1.0)) / soft, 0.0, 1.0);
    return x * x * (3.0 - 2.0 * x);
}

// A picture that is turned about the vertical axis in the middle, `far` away: where in it one looks at from s (counted
// from the middle), and in z how much closer that is; 0 = the plane isn't hit
fn turned(s: vec2f, c: f32, n: f32, far: f32) -> vec3f {
    let below = far * c - s.x * n;
    if abs(below) < 1e-4 {
        return vec3f(0.0);
    }
    let k = far * c / below;
    return vec3f(far * s.x / below, k * s.y, max(k, 0.0));
}

// Several programs, as Direct3D's compiler gives up on one with all of them.

@fragment
fn fs_move(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 0u: {   // whip: v = way in sizes of the frame, blur
            for (var i = 0; i < N; i++) {
                let s = (f32(i) - 7.5) / f32(N) * v.y;
                if m < 1.0 {
                    sum += (1.0 - m) * shot(false, x - way * size * (v.x + s), full.x);
                }
                if m > 0.0 {
                    sum += m * shot(true, x + way * size * (2.0 - v.x - s), full.y);
                }
            }
            return sum / f32(N);
        }
        case 1u: {   // through: v = how large each is (as powers of two), blur
            for (var i = 0; i < N; i++) {
                let k = exp2((f32(i) - 7.5) / f32(N) * v.z);
                if m < 1.0 {
                    sum += (1.0 - m) * shot(false, back(x, exp2(v.x) * k, 0.0), full.x);
                }
                if m > 0.0 {
                    sum += m * shot(true, back(x, exp2(v.y) * k, 0.0), full.y);
                }
            }
            return sum / f32(N);
        }
        case 2u: {   // whirl: v = turn, blur, zoom
            for (var i = 0; i < N; i++) {
                let s = (f32(i) - 7.5) / f32(N) * v.y;
                if m < 1.0 {
                    sum += (1.0 - m) * shot(false, back(x, v.z, v.x + s), full.x);
                }
                if m > 0.0 {
                    sum += m * shot(true, back(x, v.z, v.x - PI + s), full.y);
                }
            }
            return sum / f32(N);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_pull(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 3u: {   // shaking, with a hard cut: from p[2] to p[3], turn, offset, closer
            let next = p >= 0.5;
            let own = select(full.x, full.y, next);
            let short = min(size.x, size.y);
            for (var i = 0; i < N; i++) {
                let j = mix(v, u.p[3], (f32(i) + 0.5) / f32(N));
                sum += shot(next, back(x, 1.0 + j.w, j.x) + j.yz * short, own);
            }
            return sum / f32(N);
        }
        case 4u: {   // stretch: v = how long each is (as powers of two), blur
            for (var i = 0; i < N; i++) {
                let k = exp2((f32(i) - 7.5) / f32(N) * v.z);
                if m < 1.0 {
                    sum += (1.0 - m) * shot(false, vec2f(size.x - (size.x - x.x) / (exp2(v.x) * k), x.y), full.x);
                }
                if m > 0.0 {
                    sum += m * shot(true, vec2f(x.x / (exp2(v.y) * k), x.y), full.y);
                }
            }
            return sum / f32(N);
        }
        case 5u: {   // elastic push: v = way, how much of it just now
            for (var i = 0; i < N; i++) {
                let at = v.x - v.y * (f32(i) - 7.5) / f32(N);
                let a = x.x + size.x * at;
                if a < size.x {
                    sum += shot(false, vec2f(a, x.y), full.x);
                } else {
                    sum += shot(true, vec2f(a - size.x, x.y), full.y);
                }
            }
            return sum / f32(N);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_card(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 6u: {   // a card is turned over: v = turn, blur, how far away, 1 = in the middle of it
            for (var i = 0; i < N; i++) {
                let o = vec2f(f32(i % 4) - 1.5, f32(i / 4) - 1.5) * 0.25 * min(v.w * 8.0, 1.0);
                let a = v.x + (f32(i) - 7.5) / f32(N) * v.y;
                let s = (x + o - mid) * (1.0 + 0.16 * v.w);
                let q = turned(s, cos(a), sin(a), v.z);
                if q.z > 0.0 {
                    let light = mix(1.0, 0.45, abs(sin(a)));
                    let next = cos(a) < 0.0;
                    let c = shot(next, mid + vec2f(select(q.x, -q.x, next), q.y), 0.0);
                    sum += vec4f(c.rgb * light, c.a);
                }
            }
            return sum / f32(N);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_cube(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 7u: {   // a cube turns to its next side: the same numbers, and how much closer
            let h = size.x * 0.5;
            for (var i = 0; i < N; i++) {
                let o = vec2f(f32(i % 4) - 1.5, f32(i / 4) - 1.5) * 0.25 * min(v.w * 8.0, 1.0);
                let turn = clamp(v.x + (f32(i) - 7.5) / f32(N) * v.y, 0.0, PI * 0.5);
                let s = (x + o - mid) / u.p[3].x;
                for (var side = 0; side < 2; side++) {
                    let a = turn - f32(side) * PI * 0.5;
                    let c = cos(a);
                    let n = sin(a);
                    let near = (v.z + h) * c - h;
                    if near <= 0.0 {
                        continue;
                    }
                    let k = near / (v.z * c + s.x * n);
                    let at = (k * s.x + h * n) / max(c, 1e-4);
                    if k <= 0.0 || abs(at) > h + 0.001 {
                        continue;
                    }
                    let t = shot(side == 1, mid + vec2f(at, k * s.y), select(full.x, full.y, side == 1));
                    sum += vec4f(t.rgb * mix(1.0, 0.4, abs(n)), t.a);
                    break;
                }
            }
            return sum / f32(N);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_cover(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 8u: {   // stripes slide in from above and below, one after the other
            const STRIPES = 7.0;
            let i = min(floor(x.x / size.x * STRIPES), STRIPES - 1.0);
            let up = select(1.0, -1.0, u32(i) % 2u == 0u);
            let one = clamp(p * 1.9 - 0.9 * i / (STRIPES - 1.0), 0.0, 1.0);
            let before = clamp(one - 0.05, 0.0, 1.0);
            for (var j = 0; j < N; j++) {
                let q = 1.0 - mix(before, one, (f32(j) + 0.5) / f32(N));
                let b = shot(true, x + vec2f(0.0, up * size.y * q * q * q), 0.0);
                sum += b + shot(false, x, 0.0) * (1.0 - b.a);
            }
            return select(sum / f32(N), shot(true, x, 0.0), one >= 1.0);
        }
        case 9u: {   // white, burning out from the brightest parts on; quicker up than down
            let next = p >= 0.38;
            let s = select(p / 0.38, pow(max(1.0 - (p - 0.38) / 0.62, 0.0), 1.6), next);
            let c = shot(next, back(x, 1.0 + 0.06 * s, 0.0), select(full.x, full.y, next));
            let q = 1.0 - pow(max(1.0 - clamp(c.rgb, vec3f(0.0), vec3f(1.0)), vec3f(0.0)), vec3f(1.0 + 6.0 * s));
            let white = smoothstep(0.25, 1.0, s);
            let a = max(c.a, white);
            return vec4f(min(mix(q, vec3f(1.0), white), vec3f(a)), a);
        }
        case 10u: {   // the colours change one after another and drift apart
            let far = sin(PI * p);
            let o = vec2f(0.07 * far * far * size.x, 0.0);
            let z = 1.0 + 0.08 * far;
            let q = back(x, z, 0.0);
            var c = vec4f(0.0);
            for (var i = 0; i < 3; i++) {
                let part = smoothstep(0.0, 1.0, clamp((p - 0.15 * f32(i)) / 0.7, 0.0, 1.0));
                let at = q + o * (f32(i) - 1.0);
                let s = mixed(shot(false, at, full.x), shot(true, at, full.y), part);
                // not c[i]: Direct3D's compiler gives up on that
                let one = vec3f(vec3<i32>(0, 1, 2) == vec3<i32>(i));
                c = vec4f(c.rgb + s.rgb * one, max(c.a, s.a));
            }
            return c;
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_melt(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 11u: {   // the bright parts of the next picture come first
            let a = shot(false, x, 0.0);
            let b = shot(true, x, 0.0);
            return mixed(a, b, reached(p, 1.0 - luma(b.rgb), 0.35));
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

// When a drop reaches q: its place and how late it falls.
fn inked(q: vec2f, size: vec2f, one: vec4f) -> f32 {
    return length(q - one.xy * size) * 1.15 + one.z;
}

@fragment
fn fs_ink(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 12u: {   // drops of ink that spread
            let short = min(size.x, size.y);
            let q = (x - mid) / short;
            let edge = clouds(vec3f(q * 4.0, 3.0 + p * 0.4)) + 0.35 * clouds(vec3f(q * 13.0, 9.0 + p));
            let s = size / short;
            let at = min(min(inked(q, s, u.p[4]), inked(q, s, u.p[5])), min(min(inked(q, s, u.p[6]), inked(q, s, u.p[7])), min(inked(q, s, u.p[8]), inked(q, s, u.p[9]))));
            let far = clamp(at * 0.72 + (edge - 0.62) * 0.5 + 0.06, 0.0, 1.0);
            let k = reached(p, far, 0.055);
            let rim = reached(p, far, 0.2);
            let a = shot(false, x, 0.0);
            let b = shot(true, x, 0.0);
            let c = mixed(a, b, k);
            // the edge of a wet stain is darker
            let dark = 1.0 - 0.55 * 4.0 * rim * (1.0 - rim) * (1.0 - 0.6 * k) * min(p * 12.0, 1.0);
            return vec4f(c.rgb * dark, c.a);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}

@fragment
fn fs_burnt(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let v = u.p[2];
    let size = u.size;
    let mid = size * 0.5;
    let full = u.p[1].xy;
    const N = 16;
    var sum = vec4f(0.0);
    // the cut itself is hidden where everything is fastest
    let m = smoothstep(0.4, 0.6, p);
    switch u32(u.p[0].y) {
        case 13u: {   // the film burns through, from one side
            let short = min(size.x, size.y);
            let q = (x - mid) / short;
            let edge = clouds(vec3f(q * 2.2 + 5.0, p * 1.4)) - 0.5 + 0.3 * (clouds(vec3f(q * 8.0, p * 3.0)) - 0.5);
            let at = 0.5 + 0.38 * (q.x * short / size.x * 2.0) * 0.9 + edge * 0.75;
            let far = p * 1.5 - 0.25 - clamp(at, 0.0, 1.0);
            let k = smoothstep(-0.02, 0.03, far);
            let a = shot(false, x, 0.0);
            let b = shot(true, x, 0.0);
            let c = mixed(a, b, k);
            let warm = 1.25 * bell(far / select(0.10, 0.20, far < 0.0)) * smoothstep(0.0, 0.12, p) * smoothstep(0.0, 0.18, 1.0 - p);
            let l = hot(warm, vec3f(1.0, 0.42, 0.1));
            let top = max(c.a, clamp(warm, 0.0, 1.0));
            let under = c.rgb * (1.0 - 0.6 * clamp(warm, 0.0, 1.0));
            return vec4f(under + l * max(top - under, vec3f(0.0)), top);
        }
        default: {
            return mixed(shot(false, x, 0.0), shot(true, x, 0.0), p);
        }
    }
}
