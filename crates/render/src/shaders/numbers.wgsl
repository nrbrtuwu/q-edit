// The numbers of every pass that fills a whole canvas (`Numbers` in effects.rs).
struct Numbers {
    size: vec2f,    // texels of t0 in use
    at: vec2f,      // top left corner of the canvas, in texels from the picture's centre
    pic: vec2f,     // the whole picture in texels
    time: f32,      // source time in seconds
    unit: f32,      // texels in a pixel of the sequence
    p: array<vec4f, 13>,
    open: vec4f,    // x = 1: around the picture is nothing
}
@group(0) @binding(0) var<uniform> u: Numbers;

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}

// What is at a texel position of the canvas.
fn here(x: vec2f) -> vec4f {
    return tap(t0, x, u.size);
}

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
