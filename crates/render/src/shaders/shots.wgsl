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

// Where a picture that is grown z times and turned by a has what is seen at x.
fn back(x: vec2f, z: f32, a: f32) -> vec2f {
    let c = u.size * 0.5;
    let q = (x - c) / z;
    return c + vec2f(cos(a) * q.x + sin(a) * q.y, cos(a) * q.y - sin(a) * q.x);
}

