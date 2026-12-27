// Masks of clips, see renderer/mask.rs.

// One more shape on top of what the masks so far let through.
// t0: that, t1: the shape. p[0]: texel of the shape at the canvas' corner, its texels per pixel of the canvas, 1 = blurred;
// p[1]: mode (0 add, 1 subtract, 2 intersect), 1 = inverted, opacity, what there is before the first one;
// p[2]: texels of the shape in use, 1 = it is the first one, 1 = there is a shape at all
@fragment
fn fs_mask_shape(@builtin(position) f: vec4f) -> @location(0) vec4f {
    var a = u.p[1].w;
    if u.p[2].z < 0.5 {
        a = textureLoad(t0, vec2i(f.xy), 0).r;
    }
    let x = u.p[0].xy + f.xy * u.p[0].z;
    var m = 0.0;
    if u.p[2].w > 0.5 && all(x > vec2f(0.0)) && all(x < u.p[2].xy) {
        m = tap(t1, x, u.p[2].xy).r;
    }
    if u.p[1].y > 0.5 {
        m = 1.0 - m;
    }
    m = clamp(m, 0.0, 1.0) * u.p[1].z;
    switch u32(u.p[1].x) {
        case 1u: { a *= 1.0 - m; }
        case 2u: { a *= m; }
        default: { a += m - a * m; }
    }
    return vec4f(a);
}

// t0 where the masks (t2) let through, t1 elsewhere; p[0].x = 1: there is no t1, it gets transparent
@fragment
fn fs_masked(@builtin(position) f: vec4f) -> @location(0) vec4f {
    let at = vec2i(f.xy);
    let c = textureLoad(t0, at, 0);
    let a = textureLoad(t2, at, 0).r;
    if u.p[0].x > 0.5 {
        return c * a;
    }
    return mix(textureLoad(t1, at, 0), c, a);
}
