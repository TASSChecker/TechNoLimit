// Яркость обоих кадров (предыдущего и текущего) в полном разрешении.
struct LP { w: u32, h: u32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var<uniform> p: LP;
@group(0) @binding(1) var ta: texture_2d<f32>;
@group(0) @binding(2) var tb: texture_2d<f32>;
@group(0) @binding(3) var<storage, read_write> oa: array<f32>;
@group(0) @binding(4) var<storage, read_write> ob: array<f32>;

fn luma(c: vec4<f32>) -> f32 {
    return dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.w || g.y >= p.h) { return; }
    let c = vec2<i32>(i32(g.x), i32(g.y));
    let i = g.y * p.w + g.x;
    oa[i] = luma(textureLoad(ta, c, 0));
    ob[i] = luma(textureLoad(tb, c, 0));
}
