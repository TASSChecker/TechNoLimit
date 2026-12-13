// Построение промежуточного кадра: компенсация движения + защита от артефактов.
struct RP { w: f32, h: f32, alpha: f32, bw: u32, bh: u32, block: f32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var<uniform> p: RP;
@group(0) @binding(1) var ta: texture_2d<f32>;   // предыдущий кадр
@group(0) @binding(2) var tb: texture_2d<f32>;   // текущий кадр
@group(0) @binding(3) var smp: sampler;
@group(0) @binding(4) var<storage, read> mv: array<vec4<i32>>;

struct VO { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VO {
    var o: VO;
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    o.uv = vec2<f32>(x, y);
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return o;
}

fn fetch_mv(ix: i32, iy: i32) -> vec4<f32> {
    let x = clamp(ix, 0, i32(p.bw) - 1);
    let y = clamp(iy, 0, i32(p.bh) - 1);
    let v = mv[u32(y) * p.bw + u32(x)];
    return vec4<f32>(f32(v.x), f32(v.y), f32(v.z) * 0.001, 0.0);
}

@fragment
fn fs(in: VO) -> @location(0) vec4<f32> {
    let dim = vec2<f32>(p.w, p.h);
    let pix = in.uv * dim;

    // билинейная интерполяция векторов между центрами блоков (без «квадратов»)
    let g = pix / p.block - vec2<f32>(0.5, 0.5);
    let gf = floor(g);
    let f = g - gf;
    let i0 = vec2<i32>(gf);
    let m00 = fetch_mv(i0.x, i0.y);
    let m10 = fetch_mv(i0.x + 1, i0.y);
    let m01 = fetch_mv(i0.x, i0.y + 1);
    let m11 = fetch_mv(i0.x + 1, i0.y + 1);
    let m = mix(mix(m00, m10, f.x), mix(m01, m11, f.x), f.y);
    let sad = max(max(m00.z, m10.z), max(m01.z, m11.z));

    let a = p.alpha;
    let cp = textureSampleLevel(ta, smp, (pix - m.xy * a) / dim, 0.0);
    let cc = textureSampleLevel(tb, smp, (pix + m.xy * (1.0 - a)) / dim, 0.0);
    var col = mix(cp, cc, a);

    // если совпадение плохое (перекрытие, сцена сменилась) берём ближайший по времени
    // кадр без компенсации: лучше слегка «дёрнуть», чем получить призраков
    let diff = length(cp.rgb - cc.rgb);
    let bad = max(smoothstep(0.06, 0.18, sad), smoothstep(0.25, 0.6, diff));
    let nearest = select(
        textureSampleLevel(tb, smp, in.uv, 0.0),
        textureSampleLevel(ta, smp, in.uv, 0.0),
        a < 0.5
    );
    col = mix(col, nearest, bad);
    return vec4<f32>(col.rgb, 1.0);
}
