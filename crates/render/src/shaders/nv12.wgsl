// RGBA to NV12: BT.709, limited range. One call makes 4 x 2 pixels.
struct Size {
    w: u32,
    h: u32,
    row: u32,   // bytes from one row to the next
    pad: u32,
}
@group(0) @binding(0) var<uniform> size: Size;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> bytes: array<u32>;

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

@compute @workgroup_size(8, 8)
fn nv12(@builtin(global_invocation_id) id: vec3u) {
    let x = id.x * 4u;
    let y = id.y * 2u;
    if x >= size.row || y >= size.h {
        return;
    }
    // one column to the left is needed, too: a colour sample lies on every other column and takes
    // half of what is next to it
    var c: array<vec3f, 10>;
    for (var j = 0u; j < 2u; j++) {
        for (var i = 0u; i < 5u; i++) {
            let at = vec2u(min(max(x + i, 1u) - 1u, size.w - 1u), min(y + j, size.h - 1u));
            c[j * 5u + i] = textureLoad(picture, at, 0).rgb;
        }
    }
    for (var j = 0u; j < 2u; j++) {
        var word = 0u;
        for (var i = 0u; i < 4u; i++) {
            word |= u32(16.5 + 219.0 * luma(c[j * 5u + i + 1u])) << (8u * i);
        }
        bytes[(y + j) * size.row / 4u + id.x] = word;
    }
    var word = 0u;
    for (var k = 0u; k < 2u; k++) {
        let i = 2u * k;
        let m = (c[i] + 2.0 * c[i + 1u] + c[i + 2u] + c[i + 5u] + 2.0 * c[i + 6u] + c[i + 7u]) / 8.0;
        let l = luma(m);
        let cb = u32(128.5 + 224.0 * (m.b - l) / 1.8556);
        let cr = u32(128.5 + 224.0 * (m.r - l) / 1.5748);
        word |= (cb | (cr << 8u)) << (16u * k);
    }
    bytes[(size.h + id.y) * size.row / 4u + id.x] = word;
}
