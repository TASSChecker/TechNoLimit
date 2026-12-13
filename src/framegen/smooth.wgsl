// Медианный фильтр 3x3 по полю векторов: убирает одиночные выбросы.
struct SP { bw: u32, bh: u32, scale: i32, pad: u32 };
@group(0) @binding(0) var<uniform> p: SP;
@group(0) @binding(1) var<storage, read> src: array<vec4<i32>>;
@group(0) @binding(2) var<storage, read_write> dst: array<vec4<i32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.bw || g.y >= p.bh) { return; }
    var xs: array<i32, 9>;
    var ys: array<i32, 9>;
    var n = 0;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let x = clamp(i32(g.x) + i, 0, i32(p.bw) - 1);
            let y = clamp(i32(g.y) + j, 0, i32(p.bh) - 1);
            let v = src[u32(y) * p.bw + u32(x)];
            xs[n] = v.x;
            ys[n] = v.y;
            n = n + 1;
        }
    }
    for (var a = 1; a < 9; a = a + 1) {
        let k = xs[a];
        var b = a - 1;
        loop {
            if (b < 0 || xs[b] <= k) { break; }
            xs[b + 1] = xs[b];
            b = b - 1;
        }
        xs[b + 1] = k;
    }
    for (var a = 1; a < 9; a = a + 1) {
        let k = ys[a];
        var b = a - 1;
        loop {
            if (b < 0 || ys[b] <= k) { break; }
            ys[b + 1] = ys[b];
            b = b - 1;
        }
        ys[b + 1] = k;
    }
    let idx = g.y * p.bw + g.x;
    dst[idx] = vec4<i32>(xs[4] * p.scale, ys[4] * p.scale, src[idx].z, 0);
}
