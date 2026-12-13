//! GPU-часть фреймгена: оценка движения по пирамиде + построение промежуточного кадра.
use super::capture::RawFrame;
use bytemuck::{Pod, Zeroable};
use eframe::wgpu::{self, util::DeviceExt};
use std::{sync::Arc, time::Instant};
use winit::window::Window;

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn div_ceil(a: u32, b: u32) -> u32 {
    (a + b - 1) / b
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LumaParams {
    w: u32,
    h: u32,
    a: u32,
    b: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DownParams {
    sw: u32,
    sh: u32,
    dw: u32,
    dh: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MeParams {
    w: u32,
    h: u32,
    block: u32,
    range: i32,
    bw: u32,
    bh: u32,
    pbw: u32,
    parent_div: u32,
    init_scale: i32,
    use_init: u32,
    lambda: f32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SmoothParams {
    bw: u32,
    bh: u32,
    scale: i32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RenderParams {
    w: f32,
    h: f32,
    alpha: f32,
    bw: u32,
    bh: u32,
    block: f32,
    a: u32,
    b: u32,
}

struct Groups {
    luma: (u32, u32),
    down1: (u32, u32),
    down2: (u32, u32),
    me2: (u32, u32),
    me1: (u32, u32),
    me0: (u32, u32),
    smooth: (u32, u32),
}

/// Ресурсы, зависящие от размера кадра.
struct Res {
    w: u32,
    h: u32,
    bw: u32,
    bh: u32,
    tex: [wgpu::Texture; 2],
    luma_bg: [wgpu::BindGroup; 2],
    down_bg: [wgpu::BindGroup; 2],
    me_bg: [wgpu::BindGroup; 3],
    smooth_bg: wgpu::BindGroup,
    render_bg: [wgpu::BindGroup; 2],
    render_ub: wgpu::Buffer,
    groups: Groups,
}

pub struct Gpu {
    _instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    window: Arc<Window>,
    fast: bool,
    p_luma: wgpu::ComputePipeline,
    p_down: wgpu::ComputePipeline,
    p_me: wgpu::ComputePipeline,
    p_smooth: wgpu::ComputePipeline,
    p_render: wgpu::RenderPipeline,
    bgl_luma: wgpu::BindGroupLayout,
    bgl_down: wgpu::BindGroupLayout,
    bgl_me: wgpu::BindGroupLayout,
    bgl_smooth: wgpu::BindGroupLayout,
    bgl_render: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    res: Option<Res>,
    next_idx: usize,
    cur_idx: usize,
    frames: u32,
    t_cur: Instant,
    dt: f32,
}

fn ubo() -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn sbo(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn tex2d() -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

fn layout(d: &wgpu::Device, vis: wgpu::ShaderStages, kinds: &[wgpu::BindingType]) -> wgpu::BindGroupLayout {
    let entries: Vec<wgpu::BindGroupLayoutEntry> = kinds
        .iter()
        .enumerate()
        .map(|(i, k)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: vis,
            ty: k.clone(),
            count: None,
        })
        .collect();
    d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries })
}

fn compute(d: &wgpu::Device, src: &str, bgl: &wgpu::BindGroupLayout) -> wgpu::ComputePipeline {
    let m = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let l = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[bgl],
        push_constant_ranges: &[],
    });
    d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&l),
        module: &m,
        entry_point: "main",
    })
}

fn be<'a>(binding: u32, resource: wgpu::BindingResource<'a>) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry { binding, resource }
}

fn bind(d: &wgpu::Device, l: &wgpu::BindGroupLayout, e: &[wgpu::BindGroupEntry]) -> wgpu::BindGroup {
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: l, entries: e })
}

fn run_pass(enc: &mut wgpu::CommandEncoder, p: &wgpu::ComputePipeline, bg: &wgpu::BindGroup, g: (u32, u32)) {
    let mut c = enc.begin_compute_pass(&Default::default());
    c.set_pipeline(p);
    c.set_bind_group(0, bg, &[]);
    c.dispatch_workgroups(g.0, g.1, 1);
}

impl Gpu {
    pub fn new(window: Arc<Window>, backends: wgpu::Backends, fast: bool) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..Default::default() });
        let surface = instance.create_surface(window.clone()).map_err(es)?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or("не найден видеоадаптер")?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: None,
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
            },
            None,
        ))
        .map_err(es)?;

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("поверхность не поддерживается видеокартой")?;
        let caps = surface.get_capabilities(&adapter);
        // формат без sRGB: кадры уже в гамма-пространстве, повторное кодирование не нужно
        if let Some(f) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
            config.format = f;
        }
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&device, &config);

        let cs = wgpu::ShaderStages::COMPUTE;
        let bgl_luma = layout(&device, cs, &[ubo(), tex2d(), tex2d(), sbo(false), sbo(false)]);
        let bgl_down = layout(&device, cs, &[ubo(), sbo(true), sbo(true), sbo(false), sbo(false)]);
        let bgl_me = layout(&device, cs, &[ubo(), sbo(true), sbo(true), sbo(true), sbo(false)]);
        let bgl_smooth = layout(&device, cs, &[ubo(), sbo(true), sbo(false)]);
        let bgl_render = layout(
            &device,
            wgpu::ShaderStages::FRAGMENT,
            &[ubo(), tex2d(), tex2d(), wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), sbo(true)],
        );

        let p_luma = compute(&device, include_str!("luma.wgsl"), &bgl_luma);
        let p_down = compute(&device, include_str!("down.wgsl"), &bgl_down);
        let p_me = compute(&device, include_str!("me.wgsl"), &bgl_me);
        let p_smooth = compute(&device, include_str!("smooth.wgsl"), &bgl_smooth);

        let rm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(include_str!("render.wgsl").into()),
        });
        let rl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bgl_render],
            push_constant_ranges: &[],
        });
        let p_render = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&rl),
            vertex: wgpu::VertexState { module: &rm, entry_point: "vs", buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &rm,
                entry_point: "fs",
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Ok(Self {
            _instance: instance,
            surface,
            device,
            queue,
            config,
            window,
            fast,
            p_luma,
            p_down,
            p_me,
            p_smooth,
            p_render,
            bgl_luma,
            bgl_down,
            bgl_me,
            bgl_smooth,
            bgl_render,
            sampler,
            res: None,
            next_idx: 0,
            cur_idx: 0,
            frames: 0,
            t_cur: Instant::now(),
            dt: 1.0 / 60.0,
        })
    }

    /// Есть ли уже два кадра, чтобы строить промежуточные.
    pub fn ready(&self) -> bool {
        self.frames >= 2
    }

    fn build_res(&mut self, w: u32, h: u32) {
        let d = &self.device;
        let mk_tex = || {
            d.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let tex = [mk_tex(), mk_tex()];
        let view = [tex[0].create_view(&Default::default()), tex[1].create_view(&Default::default())];

        // размеры пирамиды: L0 = кадр, L1 = 1/2, L2 = 1/4
        let (w1, h1) = ((w + 1) / 2, (h + 1) / 2);
        let (w2, h2) = ((w1 + 1) / 2, (h1 + 1) / 2);
        let (bw2, bh2) = (div_ceil(w2, 8), div_ceil(h2, 8));
        let (bw1, bh1) = (div_ceil(w1, 8), div_ceil(h1, 8));
        let (bw0, bh0) = (div_ceil(w, 16), div_ceil(h, 16));
        debug_assert!(bw0 == bw1 && bh0 == bh1);

        let sb = |n: u64| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: n.max(16),
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let ub = |bytes: &[u8]| {
            d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytes,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };

        let l0a = sb(w as u64 * h as u64 * 4);
        let l0b = sb(w as u64 * h as u64 * 4);
        let l1a = sb(w1 as u64 * h1 as u64 * 4);
        let l1b = sb(w1 as u64 * h1 as u64 * 4);
        let l2a = sb(w2 as u64 * h2 as u64 * 4);
        let l2b = sb(w2 as u64 * h2 as u64 * 4);
        let mv2 = sb(bw2 as u64 * bh2 as u64 * 16);
        let mv1 = sb(bw1 as u64 * bh1 as u64 * 16);
        let mv0 = sb(bw0 as u64 * bh0 as u64 * 16);
        let mvs = sb(bw0 as u64 * bh0 as u64 * 16);
        let dummy = sb(16);

        // 1. яркость
        let u_luma = ub(bytemuck::bytes_of(&LumaParams { w, h, a: 0, b: 0 }));
        let luma_bg = [0usize, 1].map(|cur| {
            // cur = индекс текстуры с текущим кадром, предыдущий в другой
            bind(
                d,
                &self.bgl_luma,
                &[
                    be(0, u_luma.as_entire_binding()),
                    be(1, wgpu::BindingResource::TextureView(&view[1 - cur])),
                    be(2, wgpu::BindingResource::TextureView(&view[cur])),
                    be(3, l0a.as_entire_binding()),
                    be(4, l0b.as_entire_binding()),
                ],
            )
        });

        // 2. пирамида
        let u_d1 = ub(bytemuck::bytes_of(&DownParams { sw: w, sh: h, dw: w1, dh: h1 }));
        let u_d2 = ub(bytemuck::bytes_of(&DownParams { sw: w1, sh: h1, dw: w2, dh: h2 }));
        let down_bg = [
            bind(
                d,
                &self.bgl_down,
                &[
                    be(0, u_d1.as_entire_binding()),
                    be(1, l0a.as_entire_binding()),
                    be(2, l0b.as_entire_binding()),
                    be(3, l1a.as_entire_binding()),
                    be(4, l1b.as_entire_binding()),
                ],
            ),
            bind(
                d,
                &self.bgl_down,
                &[
                    be(0, u_d2.as_entire_binding()),
                    be(1, l1a.as_entire_binding()),
                    be(2, l1b.as_entire_binding()),
                    be(3, l2a.as_entire_binding()),
                    be(4, l2b.as_entire_binding()),
                ],
            ),
        ];

        // 3. поиск движения: грубо (L2), уточнение (L1), уточнение (L0)
        let lambda = 0.0015;
        let u_me2 = ub(bytemuck::bytes_of(&MeParams {
            w: w2, h: h2, block: 8, range: 8, bw: bw2, bh: bh2, pbw: 1, parent_div: 1,
            init_scale: 1, use_init: 0, lambda, pad: 0,
        }));
        let u_me1 = ub(bytemuck::bytes_of(&MeParams {
            w: w1, h: h1, block: 8, range: 2, bw: bw1, bh: bh1, pbw: bw2, parent_div: 2,
            init_scale: 2, use_init: 1, lambda, pad: 0,
        }));
        let u_me0 = ub(bytemuck::bytes_of(&MeParams {
            w, h, block: 16, range: 1, bw: bw0, bh: bh0, pbw: bw1, parent_div: 1,
            init_scale: 2, use_init: 1, lambda, pad: 0,
        }));
        let me_bg = [
            bind(
                d,
                &self.bgl_me,
                &[
                    be(0, u_me2.as_entire_binding()),
                    be(1, l2a.as_entire_binding()),
                    be(2, l2b.as_entire_binding()),
                    be(3, dummy.as_entire_binding()),
                    be(4, mv2.as_entire_binding()),
                ],
            ),
            bind(
                d,
                &self.bgl_me,
                &[
                    be(0, u_me1.as_entire_binding()),
                    be(1, l1a.as_entire_binding()),
                    be(2, l1b.as_entire_binding()),
                    be(3, mv2.as_entire_binding()),
                    be(4, mv1.as_entire_binding()),
                ],
            ),
            bind(
                d,
                &self.bgl_me,
                &[
                    be(0, u_me0.as_entire_binding()),
                    be(1, l0a.as_entire_binding()),
                    be(2, l0b.as_entire_binding()),
                    be(3, mv1.as_entire_binding()),
                    be(4, mv0.as_entire_binding()),
                ],
            ),
        ];

        // 4. сглаживание: в быстром режиме берём векторы уровня L1 (масштаб x2)
        let u_sm = ub(bytemuck::bytes_of(&SmoothParams {
            bw: bw0,
            bh: bh0,
            scale: if self.fast { 2 } else { 1 },
            pad: 0,
        }));
        let smooth_src = if self.fast { &mv1 } else { &mv0 };
        let smooth_bg = bind(
            d,
            &self.bgl_smooth,
            &[be(0, u_sm.as_entire_binding()), be(1, smooth_src.as_entire_binding()), be(2, mvs.as_entire_binding())],
        );

        // 5. вывод
        let render_ub = d.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<RenderParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let render_bg = [0usize, 1].map(|cur| {
            bind(
                d,
                &self.bgl_render,
                &[
                    be(0, render_ub.as_entire_binding()),
                    be(1, wgpu::BindingResource::TextureView(&view[1 - cur])),
                    be(2, wgpu::BindingResource::TextureView(&view[cur])),
                    be(3, wgpu::BindingResource::Sampler(&self.sampler)),
                    be(4, mvs.as_entire_binding()),
                ],
            )
        });

        let g = |x: u32, y: u32, b: u32| (div_ceil(x, b), div_ceil(y, b));
        let groups = Groups {
            luma: g(w, h, 16),
            down1: g(w1, h1, 16),
            down2: g(w2, h2, 16),
            me2: g(bw2, bh2, 8),
            me1: g(bw1, bh1, 8),
            me0: g(bw0, bh0, 8),
            smooth: g(bw0, bh0, 8),
        };

        self.res = Some(Res {
            w, h, bw: bw0, bh: bh0, tex, luma_bg, down_bg, me_bg, smooth_bg, render_bg, render_ub, groups,
        });
    }

    /// Принимает новый кадр от захвата, загружает на GPU и считает движение между ним и предыдущим.
    pub fn push_frame(&mut self, f: &RawFrame) {
        if self.res.as_ref().map(|r| (r.w, r.h)) != Some((f.w, f.h)) {
            self.build_res(f.w, f.h);
            self.frames = 0;
            self.next_idx = 0;
        }
        let needed = f.pitch as usize * f.h as usize;
        if f.pitch < f.w * 4 || f.data.len() < needed {
            return;
        }
        let cur = self.next_idx;
        let r = self.res.as_ref().unwrap();

        self.queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &r.tex[cur],
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &f.data[..needed],
            wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(f.pitch), rows_per_image: Some(f.h) },
            wgpu::Extent3d { width: f.w, height: f.h, depth_or_array_layers: 1 },
        );

        if self.frames > 0 {
            let dt = f.t.duration_since(self.t_cur).as_secs_f32();
            // длинные паузы (статичная картинка, пауза в игре) в среднее не берём
            if (0.004..0.1).contains(&dt) {
                self.dt = self.dt * 0.8 + dt * 0.2;
            }
        }
        self.t_cur = f.t;
        self.cur_idx = cur;
        self.next_idx = 1 - cur;
        self.frames += 1;

        if self.frames >= 2 {
            let g = &r.groups;
            let mut enc = self.device.create_command_encoder(&Default::default());
            run_pass(&mut enc, &self.p_luma, &r.luma_bg[cur], g.luma);
            run_pass(&mut enc, &self.p_down, &r.down_bg[0], g.down1);
            run_pass(&mut enc, &self.p_down, &r.down_bg[1], g.down2);
            run_pass(&mut enc, &self.p_me, &r.me_bg[0], g.me2);
            run_pass(&mut enc, &self.p_me, &r.me_bg[1], g.me1);
            if !self.fast {
                run_pass(&mut enc, &self.p_me, &r.me_bg[2], g.me0);
            }
            run_pass(&mut enc, &self.p_smooth, &r.smooth_bg, g.smooth);
            self.queue.submit(Some(enc.finish()));
        }
    }

    /// Рисует очередной кадр вывода. Доля alpha определяется временем с прихода последнего кадра,
    /// так что работает при любом соотношении частоты игры и монитора.
    pub fn render(&mut self) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        if size.width != self.config.width || size.height != self.config.height {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
        }
        let Some(r) = self.res.as_ref() else { return };

        let alpha = (self.t_cur.elapsed().as_secs_f32() / self.dt).clamp(0.0, 1.0);
        self.queue.write_buffer(
            &r.render_ub,
            0,
            bytemuck::bytes_of(&RenderParams {
                w: r.w as f32,
                h: r.h as f32,
                alpha,
                bw: r.bw,
                bh: r.bh,
                block: 16.0,
                a: 0,
                b: 0,
            }),
        );

        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Outdated) | Err(wgpu::SurfaceError::Lost) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Err(_) => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rp.set_pipeline(&self.p_render);
            rp.set_bind_group(0, &r.render_bg[self.cur_idx], &[]);
            rp.draw(0..3, 0..1);
        }
        self.queue.submit(Some(enc.finish()));
        frame.present();
    }
}
