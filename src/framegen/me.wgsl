// Поиск движения по блокам (SAD). Один поток = один блок.
// Используется на трёх уровнях пирамиды: грубый поиск и два уточнения.
struct P {
    w: u32, h: u32,          // размер уровня в пикселях
    block: u32,              // сторона блока
    range: i32,              // радиус поиска вокруг начального вектора
    bw: u32, bh: u32,        // блоков по X и Y
    pbw: u32,                // ширина сетки родительских блоков
    parent_div: u32,         // сколько блоков этого уровня на один родительский (по оси)
    init_scale: i32,         // масштаб вектора родителя при переходе на этот уровень
    use_init: u32,
    lambda: f32,             // штраф за отклонение от начального вектора
    pad: u32,
};
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> la: array<f32>;       // предыдущий кадр
@group(0) @binding(2) var<storage, read> lb: array<f32>;       // текущий кадр
@group(0) @binding(3) var<storage, read> init_mv: array<vec4<i32>>;
@group(0) @binding(4) var<storage, read_write> out_mv: array<vec4<i32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.bw || gid.y >= p.bh) { return; }
    let bs = i32(p.block);
    let x0 = i32(gid.x) * bs;
    let y0 = i32(gid.y) * bs;
    let w = i32(p.w);
    let h = i32(p.h);

    var base = vec2<i32>(0, 0);
    if (p.use_init != 0u) {
        let pi = (gid.y / p.parent_div) * p.pbw + (gid.x / p.parent_div);
        let iv = init_mv[pi];
        base = vec2<i32>(iv.x, iv.y) * p.init_scale;
    }

    var best_cost = 1e30;
    var best = base;
    var best_sad = 0.0;
    for (var oy = -p.range; oy <= p.range; oy = oy + 1) {
        for (var ox = -p.range; ox <= p.range; ox = ox + 1) {
            let dx = base.x + ox;
            let dy = base.y + oy;
            var sad = 0.0;
            for (var j = 0; j < bs; j = j + 1) {
                let yy = y0 + j;
                if (yy >= h) { break; }
                let ya = yy * w;
                let yb = clamp(yy + dy, 0, h - 1) * w;
                for (var i = 0; i < bs; i = i + 1) {
                    let xx = x0 + i;
                    if (xx >= w) { break; }
                    let xb = clamp(xx + dx, 0, w - 1);
                    sad = sad + abs(la[ya + xx] - lb[yb + xb]);
                }
            }
            let cost = sad + p.lambda * f32(abs(ox) + abs(oy)) * f32(bs * bs);
            if (cost < best_cost) {
                best_cost = cost;
                best = vec2<i32>(dx, dy);
                best_sad = sad;
            }
        }
    }
    let area = f32(bs * bs);
    out_mv[gid.y * p.bw + gid.x] = vec4<i32>(best.x, best.y, i32(best_sad / area * 1000.0), 0);
}
