// Bringing layers together: blend modes, transitions, the finished picture.

// The alpha of files isn't multiplied in yet.
@fragment
fn fs_premultiply(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = textureLoad(t0, vec2i(f.xy), 0);
    return vec4f(c.rgb * c.a, c.a);
}

// To 8 bit. A little noise instead of rounding keeps gradients free of steps; values that are
// already exact stay as they are: half a step, less what 16 bit floats may be off (an eighth).
@fragment
fn fs_finish(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let c = clamp(textureLoad(t0, vec2i(f.xy), 0), vec4f(0.0), vec4f(1.0));
    let n = vec3f(
        fract(52.9829189 * fract(dot(f.xy, vec2f(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(f.xy + 47.0, vec2f(0.06711056, 0.00583715)))),
        fract(52.9829189 * fract(dot(f.xy + 113.0, vec2f(0.06711056, 0.00583715)))),
    );
    return vec4f(c.rgb + (n - 0.5) * 0.74 / 255.0, c.a);
}

fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        return b - (1.0 - 2.0 * s) * b * (1.0 - b);
    }
    let q = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= 0.25);
    return b + (2.0 * s - 1.0) * (q - b);
}

// b: what is below, s: the layer; the numbers of the modes are those of `Blend`.
fn blended(mode: u32, b: vec3f, s: vec3f) -> vec3f {
    let hard = select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, s <= vec3f(0.5));
    let over = select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b <= vec3f(0.5));
    switch mode {
        case 1u: { return min(b + s, vec3f(1.0)); }
        case 2u: { return b + s - b * s; }
        case 3u: { return max(b, s); }
        case 4u: { return b * s; }
        case 5u: { return min(b, s); }
        case 6u: { return over; }
        case 7u: { return vec3f(soft_light(b.r, s.r), soft_light(b.g, s.g), soft_light(b.b, s.b)); }
        case 8u: { return hard; }
        case 9u: { return abs(b - s); }
        default: { return s; }
    }
}

// t0: below, t1: the layer, p[0].x: mode
@fragment
fn fs_blend(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let b = textureLoad(t0, vec2i(f.xy), 0);
    let s = textureLoad(t1, vec2i(f.xy), 0);
    if s.a <= 0.0 {
        return b;
    }
    let one = vec3f(1.0);
    let c = blended(u32(u.p[0].x), min(b.rgb / max(b.a, 1e-5), one), min(s.rgb / s.a, one));
    return vec4f(s.rgb * (1.0 - b.a) + b.rgb * (1.0 - s.a) + s.a * b.a * c, s.a + b.a - s.a * b.a);
}

// ---- transitions: t0 the clip before, t1 the next one, p[0] = progress, way, direction x, y,
// p[1].xy = 1 when the clip fills the frame, z = colour of a dip

// One of the two at x. Beyond its edge there is nothing, or, when it fills the frame, its mirror
// image, so that no black shows behind something that turns or shrinks.
fn shot(next: bool, x: vec2f, full: f32) -> vec4f {
    var y = x;
    var k = 1.0;
    if full > 0.5 {
        let m = x - floor(x / (2.0 * u.size)) * 2.0 * u.size;
        y = u.size - abs(u.size - m);
    } else {
        let e = clamp(min(x, u.size - x) + 0.5, vec2f(0.0), vec2f(1.0));
        k = e.x * e.y;
    }
    if next {
        return tap(t1, y, u.size) * k;
    }
    return tap(t0, y, u.size) * k;
}

fn dip(a: vec4f, b: vec4f, q: f32) -> vec4f {
    let more = b.a * (1.0 - a.a) * q;
    return vec4f(a.rgb * (1.0 - q) + u.p[1].z * (a.a * q + more), a.a + more);
}

// Where a picture that is grown z times and turned by a has what is seen at x.
fn back(x: vec2f, z: f32, a: f32) -> vec2f {
    let c = u.size * 0.5;
    let q = (x - c) / z;
    return c + vec2f(cos(a) * q.x + sin(a) * q.y, cos(a) * q.y - sin(a) * q.x);
}

@fragment
fn fs_transition(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let x = f.xy;
    let p = u.p[0].x;
    let way = u.p[0].zw;
    let wide = u.size;
    let a = tap(t0, x, u.size);
    let b = tap(t1, x, u.size);
    switch u32(u.p[0].y) {
        case 1u: {   // through a colour
            if p < 0.5 {
                return dip(a, b, 2.0 * p);
            }
            return dip(b, a, 2.0 - 2.0 * p);
        }
        case 2u: {   // slides over the other
            let c = shot(true, x + way * wide * (1.0 - p), 0.0);
            return c + a * (1.0 - c.a);
        }
        case 3u: {   // pushes the other out
            return shot(false, x - way * wide * p, 0.0) + shot(true, x + way * wide * (1.0 - p), 0.0);
        }
        case 4u: {   // wipe with a slightly soft edge
            let q = dot(x / wide - 0.5, way) + 0.5;
            let soft = 0.02;
            return mix(a, b, smoothstep(0.0, 1.0, (p * (1.0 + soft) - q) / soft));
        }
        case 5u: {   // a circle opens
            let r = p * (length(wide) * 0.5 + 1.0);
            return mix(a, b, clamp(r - length(x - wide * 0.5) + 0.5 * step(1e-4, p), 0.0, 1.0));
        }
        case 6u: {   // like the hand of a clock
            let q = x - wide * 0.5;
            let turn = atan2(-q.x, q.y) + PI;   // 0 at the top, clockwise
            let far = (p * 2.0 * PI + step(1.0, p) - turn) * max(length(q), 1.0);
            return mix(a, b, clamp(far + 0.5, 0.0, 1.0) * step(1e-4, p));
        }
        case 7u, 8u: {   // the camera flies through, or turns; both with motion blur
            let e = smoothstep(0.0, 1.0, p);
            let fast = sin(PI * p);
            let spin = u.p[0].y > 7.5;
            let m = smoothstep(0.3, 0.7, p);
            const N = 20;
            let jitter = rand(i32(x.x), i32(x.y), 7).x;
            var sum = vec4f(0.0);
            for (var i = 0; i < N; i++) {
                let s = (f32(i) + jitter) / f32(N) - 0.5;
                if spin {
                    let z = 1.0 + 0.5 * fast;
                    let blur = 0.35 * fast * s;
                    sum += mix(
                        shot(false, back(x, z, 1.7 * e + blur), u.p[1].x),
                        shot(true, back(x, z, 1.7 * (e - 1.0) + blur), u.p[1].y), m);
                } else {
                    let k = exp2(0.4 * fast * s);
                    let z = select(vec2f(-0.9 * e, 1.1 * (1.0 - e)), vec2f(1.1 * e, -0.9 * (1.0 - e)), way.x > 0.0);
                    sum += mix(
                        shot(false, back(x, exp2(z.x) * k, 0.0), u.p[1].x),
                        shot(true, back(x, exp2(z.y) * k, 0.0), u.p[1].y), m);
                }
            }
            return sum / f32(N);
        }
        case 9u: {   // broken signal, new for every step
            let step_ = i32(floor(p * 14.0));
            let g = sin(PI * p);
            let y = x.y / wide.y;
            var shift = 0.0;
            var next = false;
            for (var i = 0; i < 3; i++) {
                let rows = f32(5 + 11 * i);
                let r = rand(i32(floor(y * rows + f32(step_) * 0.37)), step_, i);
                shift += (r.x - 0.5) * step(r.y, 0.45) * g * (0.3 - 0.08 * f32(i));
                if i == 1 {
                    next = r.z < p;
                }
            }
            let r = rand(i32(floor(x.x / wide.x * 9.0)), i32(floor(y * 7.0)), step_ + 99);
            if r.x < 0.25 * g {
                next = r.y < p;
                shift += (r.z - 0.5) * 0.2 * g;
            }
            let full = select(u.p[1].x, u.p[1].y, next);
            let far = vec2f(0.022 * g * wide.x * (0.4 + rand(step_, 5, 5).x), 0.0);
            let q = x + vec2f(shift * wide.x, 0.0);
            let c = shot(next, q, full);
            return vec4f(shot(next, q + far, full).r, c.g, shot(next, q - far, full).b, c.a);
        }
        default: {
            return mix(a, b, p);
        }
    }
}
