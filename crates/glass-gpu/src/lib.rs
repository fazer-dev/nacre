//! glass-gpu: GPU (wgpu) implementation of the liquid-glass material.
//! The WGSL shader mirrors the CPU reference in glass-ui so both produce the same look.
use bytemuck::{Pod, Zeroable};
use glass_ui::{Rect, Tokens};
use wgpu::util::DeviceExt;

pub const SHADER: &str = include_str!("liquid_glass.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Params {
    pub rect: [f32; 4],
    pub shape: [f32; 4],
    pub tint: [f32; 4],
    pub border: [f32; 4],
    pub view: [f32; 4],
}

impl Params {
    pub fn new(r: Rect, radius: f32, t: &Tokens, view: (f32, f32)) -> Params {
        let f = |v: u8| v as f32 / 255.0;
        Params {
            rect: [r.x, r.y, r.w, r.h],
            shape: [radius, t.bezel, t.refraction, t.chromatic],
            tint: [f(t.glass_tint[0]), f(t.glass_tint[1]), f(t.glass_tint[2]), f(t.glass_tint[3])],
            border: [f(t.glass_border_hi[3]), f(t.glass_border_lo[3]), 34.0 / 255.0, 0.0],
            view: [view.0, view.1, 0.0, 0.0],
        }
    }
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: wgpu::AdapterInfo,
}

/// Result of trying every adapter the system exposes (kept as evidence: includes failures).
pub struct AdapterAttempt {
    pub name: String,
    pub device_type: String,
    pub backend: String,
    pub driver: String,
    pub result: Result<Gpu, String>,
}

pub fn try_all_adapters() -> Vec<AdapterAttempt> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    adapters
        .into_iter()
        .map(|a| {
            let info = a.get_info();
            let result = pollster::block_on(a.request_device(&wgpu::DeviceDescriptor::default()))
                .map(|(device, queue)| Gpu { device, queue, info: info.clone() })
                .map_err(|e| e.to_string());
            AdapterAttempt {
                name: info.name.clone(),
                device_type: format!("{:?}", info.device_type),
                backend: format!("{:?}", info.backend),
                driver: format!("{} {}", info.driver, info.driver_info),
                result,
            }
        })
        .collect()
}

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct GlassRenderer {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl GlassRenderer {
    pub fn new(gpu: &Gpu) -> GlassRenderer {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid_glass"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex(1),
                tex(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        GlassRenderer { pipeline, bgl, sampler }
    }

    /// Record one glass draw into `pass`'s target (which must already hold the backdrop).
    pub fn draw(&self, gpu: &Gpu, enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, blurred: &wgpu::TextureView, soft: &wgpu::TextureView, p: &Params) {
        let ubuf = gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glass params"),
            contents: bytemuck::bytes_of(p),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(blurred) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(soft) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glass pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn upload(gpu: &Gpu, w: u32, h: u32, rgba: &[u8], usage: wgpu::TextureUsages) -> wgpu::Texture {
    gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba,
    )
}

/// Render one glass surface over `backdrop` (RGBA8, w*4 must be a multiple of 256) and read it back.
pub fn render_once(gpu: &Gpu, renderer: &GlassRenderer, w: u32, h: u32, backdrop: &[u8], blurred: &[u8], soft: &[u8], p: &Params) -> Vec<u8> {
    assert_eq!((w * 4) % 256, 0, "row pitch must be 256-aligned for readback");
    let target = upload(gpu, w, h, backdrop, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING);
    let blur_t = upload(gpu, w, h, blurred, wgpu::TextureUsages::TEXTURE_BINDING);
    let soft_t = upload(gpu, w, h, soft, wgpu::TextureUsages::TEXTURE_BINDING);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (w * h * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(gpu, &mut enc, &target.create_view(&Default::default()), &blur_t.create_view(&Default::default()), &soft_t.create_view(&Default::default()), p);
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([enc.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped range").to_vec();
    readback.unmap();
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::{Canvas, Settings};

    const W: u32 = 256;
    const H: u32 = 160;
    const RECT: Rect = Rect::new(40.0, 30.0, 176.0, 100.0);

    fn stripes() -> Vec<u8> {
        let mut v = vec![0u8; (W * H * 4) as usize];
        for y in 0..H {
            for x in 0..W {
                let s = if (x / 6) % 2 == 0 { 230u8 } else { 30 };
                let i = ((y * W + x) * 4) as usize;
                v[i..i + 4].copy_from_slice(&[s, s / 2 + 40, 255 - s, 255]);
            }
        }
        v
    }
    fn tokens(refraction: f32, chromatic: f32) -> Tokens {
        Tokens::from_settings(&Settings { refraction, chromatic, blur: 0.0, legibility: false, ..Default::default() })
    }
    fn px(v: &[u8], x: u32, y: u32) -> [u8; 4] {
        let i = ((y * W + x) * 4) as usize;
        v[i..i + 4].try_into().unwrap()
    }
    fn left_edge(v: &[u8]) -> Vec<[u8; 4]> {
        (45..115).flat_map(|y| (41..46).map(move |x| (x, y))).map(|(x, y)| px(v, x, y)).collect()
    }
    fn cpu(refraction: f32, chromatic: f32) -> Vec<u8> {
        let mut c = Canvas::new(W, H);
        c.pm.data_mut().copy_from_slice(&stripes());
        c.glass(RECT, 18.0, &tokens(refraction, chromatic));
        c.pm.data().to_vec()
    }

    #[test]
    fn shader_validates_without_a_gpu() {
        let module = naga::front::wgsl::parse_str(SHADER).expect("WGSL parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("WGSL validates");
    }

    #[test]
    fn gpu_matches_cpu_reference_behaviour() {
        let attempts = try_all_adapters();
        for a in &attempts {
            println!("adapter: {} [{} / {}] driver={} -> {}", a.name, a.device_type, a.backend, a.driver, a.result.as_ref().map(|_| "device ok".to_string()).unwrap_or_else(|e| format!("FAILED: {e}")));
        }
        let mut ran = 0;
        for a in attempts.iter().filter(|a| a.result.is_ok()) {
            let gpu = a.result.as_ref().ok().unwrap();
            let r = GlassRenderer::new(gpu);
            let s = stripes();
            let run = |refr: f32, chroma: f32| render_once(gpu, &r, W, H, &s, &s, &s, &Params::new(RECT, 18.0, &tokens(refr, chroma), (W as f32, H as f32)));
            let off = run(0.0, 0.0);
            let on = run(0.9, 0.0);
            let ca = run(0.9, 1.0);
            // outside the glass: untouched backdrop
            assert_eq!(px(&on, 5, 5), px(&s, 5, 5), "[{}] outside must be untouched", a.name);
            // interior identical with and without refraction
            assert_eq!(px(&off, 128, 80), px(&on, 128, 80), "[{}] interior untouched by refraction", a.name);
            // interior matches the CPU reference (same tint/sheen maths)
            let c = cpu(0.9, 0.0);
            for ch in 0..3 {
                let d = (px(&on, 128, 80)[ch] as i32 - px(&c, 128, 80)[ch] as i32).abs();
                assert!(d <= 3, "[{}] interior differs from CPU by {d} on channel {ch}", a.name);
            }
            // refraction changes the bezel; chromatic aberration separates R and B, green is the reference
            let changed = left_edge(&off).iter().zip(left_edge(&on)).filter(|(a, b)| *a != b).count();
            assert!(changed > 100, "[{}] bezel should change, changed={changed}", a.name);
            let (a0, b0) = (left_edge(&on), left_edge(&ca));
            let d = |ch: usize| -> i32 { a0.iter().zip(&b0).map(|(p, q)| (p[ch] as i32 - q[ch] as i32).abs()).sum() };
            let (dr, dg, db) = (d(0), d(1), d(2));
            assert!(dr > 1500 && db > 1500 && dg < dr / 2 && dg < db / 2, "[{}] chromatic: r={dr} g={dg} b={db}", a.name);
            // numeric closeness to the CPU reference over the whole surface (CPU softens its refraction source; GPU test feeds raw)
            let cc = cpu(0.9, 0.0);
            let mad: f64 = on.iter().zip(&cc).map(|(a, b)| (*a as i32 - *b as i32).abs() as f64).sum::<f64>() / on.len() as f64;
            println!("[{}] mean |GPU-CPU| over full frame = {:.3} /255", a.name, mad);
            assert!(mad < 6.0, "[{}] GPU vs CPU mean abs diff too large: {mad}", a.name);
            if let Ok(dir) = std::env::var("GLASS_GPU_OUT") {
                let save = |name: &str, data: &[u8]| {
                    std::fs::create_dir_all(&dir).ok();
                    std::fs::write(format!("{dir}/{name}"), tiny_png(data).unwrap()).ok();
                };
                save("gpu-optics-on.png", &on);
                save("gpu-optics-off.png", &off);
                save("gpu-chromatic.png", &ca);
                save("cpu-reference.png", &cc);
            }
            ran += 1;
        }
        println!("GPU parity tests ran on {ran} adapter(s)");
        if ran == 0 {
            panic!("no usable GPU adapter; attempts: {}", attempts.iter().map(|a| format!("{}: {:?}", a.name, a.result.as_ref().err())).collect::<Vec<_>>().join("; "));
        }
    }

    fn tiny_png(data: &[u8]) -> Option<Vec<u8>> {
        let mut pm = tiny_skia::Pixmap::new(W, H)?;
        pm.data_mut().copy_from_slice(data);
        pm.encode_png().ok()
    }
}
