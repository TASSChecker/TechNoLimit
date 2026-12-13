// Уменьшение яркости в 2 раза (среднее по 2x2) для обоих кадров.
struct DP { sw: u32, sh: u32, dw: u32, dh: u32 };
@group(0) @binding(0) var<uniform> p: DP;
@group(0) @binding(1) var<storage, read> sa: array<f32>;
@group(0) @binding(2) var<storage, read> sb: array<f32>;
@group(0) @binding(3) var<storage, read_write> da: array<f32>;
@group(0) @binding(4) var<storage, read_write> db: array<f32>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dw || g.y >= p.dh) { return; }
    let x0 = min(g.x * 2u, p.sw - 1u);
    let x1 = min(g.x * 2u + 1u, p.sw - 1u);
    let y0 = min(g.y * 2u, p.sh - 1u);
    let y1 = min(g.y * 2u + 1u, p.sh - 1u);
    let i = g.y * p.dw + g.x;
    da[i] = 0.25 * (sa[y0 * p.sw + x0] + sa[y0 * p.sw + x1] + sa[y1 * p.sw + x0] + sa[y1 * p.sw + x1]);
    db[i] = 0.25 * (sb[y0 * p.sw + x0] + sb[y0 * p.sw + x1] + sb[y1 * p.sw + x0] + sb[y1 * p.sw + x1]);
}
