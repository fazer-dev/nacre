//! GPU renderer: wallpaper + layers (each: GPU ops then CPU-drawn pixels) -> framebuffer -> window surface.
use crate::{Gpu, SHADER};
use bytemuck::{Pod, Zeroable};
use glass_ui::canvas::{GlassParams, Layer, Op};
use tiny_skia::Pixmap;
use wgpu::util::DeviceExt;

pub const FB_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
struct Uni {
    rect: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    g: [f32; 4],
}

struct Tex {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

fn make_tex(d: &wgpu::Device, w: u32, h: u32, usage: wgpu::TextureUsages) -> Tex {
    let tex = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FB_FORMAT,
        usage,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    Tex { tex, view, w: w.max(1), h: h.max(1) }
}

struct Pipes {
    blit: wgpu::RenderPipeline,
    blit_opaque: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    dim: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    present: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

#[derive(Default)]
pub struct Stats {
    pub passes: u32,
    pub glass_ops: u32,
}

pub struct Renderer {
    pub gpu: Gpu,
    bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    pipes: Pipes,
    sampler: wgpu::Sampler,
    dummy: Tex,
    size: (u32, u32),
    fb: Tex,
    backdrop: Tex,
    half: Tex,
    half2: Tex,
    quarter: Tex,
    quarter2: Tex,
    wallpaper: Option<Tex>,
    wallpaper_fp: u64,
    force_upload: bool,
    layers: Vec<Option<Tex>>,
    /// Fingerprint of what each layer texture holds: an unchanged layer is not sent to the GPU again.
    layer_fp: Vec<u64>,
    /// Passes onto the picture are limited to this rectangle while set.
    scissor: Option<[u32; 4]>,
    /// The staging buffer `read_fb` copies the picture into, kept between frames.
    readback: std::cell::RefCell<Option<wgpu::Buffer>>,
    pub stats: Stats,
}

fn target(blend: Option<wgpu::BlendState>, format: wgpu::TextureFormat) -> [Option<wgpu::ColorTargetState>; 1] {
    [Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })]
}

impl Renderer {
    pub fn new(gpu: Gpu, size: (u32, u32)) -> Renderer {
        let d = &gpu.device;
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("compose"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("compose bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("compose layout"), bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let mk = |vs: &str, fs: &str, blend: Option<wgpu::BlendState>, format: wgpu::TextureFormat| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &target(blend, format) }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pm = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let pipes = Pipes {
            blit: mk("vs_quad", "fs_blit", pm, FB_FORMAT),
            blit_opaque: mk("vs_quad", "fs_blit", None, FB_FORMAT),
            shadow: mk("vs_quad", "fs_shadow", pm, FB_FORMAT),
            dim: mk("vs_quad", "fs_dim", pm, FB_FORMAT),
            down: mk("vs_full", "fs_down", None, FB_FORMAT),
            blur: mk("vs_full", "fs_blur", None, FB_FORMAT),
            glass: mk("vs_quad", "fs_glass", pm, FB_FORMAT),
            present: None,
        };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let dummy = make_tex(d, 1, 1, wgpu::TextureUsages::TEXTURE_BINDING);
        let (fb, backdrop, half, half2, quarter, quarter2) = Self::targets(d, size);
        Renderer { gpu, bgl, layout, module, pipes, sampler, dummy, size, fb, backdrop, half, half2, quarter, quarter2, wallpaper: None, wallpaper_fp: 0, force_upload: false, layers: vec![], layer_fp: vec![], scissor: None, readback: Default::default(), stats: Stats::default() }
    }

    fn targets(d: &wgpu::Device, (w, h): (u32, u32)) -> (Tex, Tex, Tex, Tex, Tex, Tex) {
        use wgpu::TextureUsages as U;
        let rt = U::RENDER_ATTACHMENT | U::TEXTURE_BINDING;
        (
            make_tex(d, w, h, rt | U::COPY_SRC | U::COPY_DST),
            make_tex(d, w, h, U::TEXTURE_BINDING | U::COPY_DST),
            make_tex(d, w / 2, h / 2, rt),
            make_tex(d, w / 2, h / 2, rt),
            make_tex(d, w / 4, h / 4, rt),
            make_tex(d, w / 4, h / 4, rt),
        )
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        if size != self.size && size.0 > 0 && size.1 > 0 {
            self.size = size;
            let (fb, backdrop, half, half2, quarter, quarter2) = Self::targets(&self.gpu.device, size);
            self.fb = fb;
            self.backdrop = backdrop;
            self.half = half;
            self.half2 = half2;
            self.quarter = quarter;
            self.quarter2 = quarter2;
            self.wallpaper = None;
        }
    }
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    fn ensure_present(&mut self, format: wgpu::TextureFormat) {
        if self.pipes.present.as_ref().map(|(f, _)| *f) != Some(format) {
            let d = &self.gpu.device;
            let p = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("present"),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &self.module, entry_point: Some("fs_present"), compilation_options: Default::default(), targets: &target(None, format) }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            self.pipes.present = Some((format, p));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(&mut self, enc: &mut wgpu::CommandEncoder, pipeline: PipeId, dst: DstId, clear: bool, u: &Uni, t0: TexId, t1: TexId, verts: u32) {
        let buf = self.gpu.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::bytes_of(u), usage: wgpu::BufferUsages::UNIFORM });
        let tv = |id: TexId, s: &Self| -> *const wgpu::TextureView {
            match id {
                TexId::Dummy => &s.dummy.view,
                TexId::Fb => &s.fb.view,
                TexId::Backdrop => &s.backdrop.view,
                TexId::Half => &s.half.view,
                TexId::Half2 => &s.half2.view,
                TexId::Quarter => &s.quarter.view,
                TexId::Quarter2 => &s.quarter2.view,
                TexId::Wallpaper => &s.wallpaper.as_ref().unwrap().view,
                TexId::Layer(i) => &s.layers[i].as_ref().unwrap().view,
            }
        };
        // SAFETY: the views live in `self` and are not mutated while the pass is recorded below.
        let (v0, v1) = unsafe { (&*tv(t0, self), &*tv(t1, self)) };
        let bind = self.gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(v0) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(v1) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let dst_view: *const wgpu::TextureView = match dst {
            DstId::Fb => &self.fb.view,
            DstId::Half => &self.half.view,
            DstId::Half2 => &self.half2.view,
            DstId::Quarter => &self.quarter.view,
            DstId::Quarter2 => &self.quarter2.view,
            DstId::External(p) => p,
        };
        let pipe = match pipeline {
            PipeId::Blit => &self.pipes.blit,
            PipeId::BlitOpaque => &self.pipes.blit_opaque,
            PipeId::Shadow => &self.pipes.shadow,
            PipeId::Dim => &self.pipes.dim,
            PipeId::Down => &self.pipes.down,
            PipeId::Blur => &self.pipes.blur,
            PipeId::Glass => &self.pipes.glass,
            PipeId::Present => &self.pipes.present.as_ref().unwrap().1,
        };
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: unsafe { &*dst_view },
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(wgpu::Color::BLACK) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, &bind, &[]);
        if let (Some([x, y, w, h]), DstId::Fb) = (self.scissor, dst) {
            rp.set_scissor_rect(x, y, w, h);
        }
        rp.draw(0..verts, 0..1);
        self.stats.passes += 1;
    }

    fn upload(&self, t: &Tex, data: &[u8]) {
        self.gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.w * 4), rows_per_image: Some(t.h) },
            wgpu::Extent3d { width: t.w, height: t.h, depth_or_array_layers: 1 },
        );
    }

    fn glass_op(&mut self, enc: &mut wgpu::CommandEncoder, g: &GlassParams, layer_alpha: f32, scale: f32, anchor: (f32, f32)) {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        self.stats.glass_ops += 1;
        // 1. snapshot what is under the glass right now
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.fb.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &self.backdrop.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: self.fb.w, height: self.fb.h, depth_or_array_layers: 1 },
        );
        let (hw, hh) = (self.half.w as f32, self.half.h as f32);
        let (qw, qh) = (self.quarter.w as f32, self.quarter.h as f32);
        let mut u = Uni::default();
        // 2. half-res copy, lightly blurred (refraction source)
        u.a = [1.0 / w, 1.0 / h, 0.0, 0.0];
        u.e = [hw, hh, 0.0, 0.0];
        self.pass(enc, PipeId::Down, DstId::Half, true, &u, TexId::Backdrop, TexId::Dummy, 3);
        let mut ub = Uni::default();
        ub.e = [hw, hh, 0.0, 0.0];
        ub.a = [1.0 / hw, 0.0, 1.1, 0.0];
        self.pass(enc, PipeId::Blur, DstId::Half2, true, &ub, TexId::Half, TexId::Dummy, 3);
        ub.a = [0.0, 1.0 / hh, 1.1, 0.0];
        self.pass(enc, PipeId::Blur, DstId::Half, true, &ub, TexId::Half2, TexId::Dummy, 3);
        // 3. quarter-res, strongly blurred (frosted interior)
        let blurred = g.blur >= 1.0;
        if blurred {
            u.a = [1.0 / hw, 1.0 / hh, 0.0, 0.0];
            u.e = [qw, qh, 0.0, 0.0];
            self.pass(enc, PipeId::Down, DstId::Quarter, true, &u, TexId::Half, TexId::Dummy, 3);
            let sigma = (g.blur * 0.27).max(0.3);
            let mut uq = Uni::default();
            uq.e = [qw, qh, 0.0, 0.0];
            uq.a = [1.0 / qw, 0.0, sigma, 0.0];
            self.pass(enc, PipeId::Blur, DstId::Quarter2, true, &uq, TexId::Quarter, TexId::Dummy, 3);
            uq.a = [0.0, 1.0 / qh, sigma, 0.0];
            self.pass(enc, PipeId::Blur, DstId::Quarter, true, &uq, TexId::Quarter2, TexId::Dummy, 3);
        }
        // 4. the glass itself
        let r = glass_ui::Rect::new(anchor.0 + (g.rect.x - anchor.0) * scale, anchor.1 + (g.rect.y - anchor.1) * scale, g.rect.w * scale, g.rect.h * scale);
        let (radius, bezel) = (g.radius * scale, g.bezel * scale.max(0.5));
        let mut ug = Uni::default();
        ug.rect = [r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0];
        ug.a = [radius, bezel, g.refraction, g.chromatic];
        ug.b = [r.x, r.y, r.w, r.h];
        let f = |v: u8| v as f32 / 255.0;
        ug.c = match g.opaque {
            Some(o) => [f(o[0]), f(o[1]), f(o[2]), 1.0],
            None => [f(g.tint[0]), f(g.tint[1]), f(g.tint[2]), f(g.tint[3])],
        };
        ug.d = [f(g.border_hi), f(g.border_lo), layer_alpha, if g.legibility { 1.0 } else { 0.0 }];
        ug.f = [f(g.text_dim[0]), f(g.text_dim[1]), f(g.text_dim[2]), g.specular];
        ug.e = [w, h, g.light_angle.to_radians(), if g.opaque.is_some() { 1.0 } else { 0.0 }];
        ug.g = [g.clarity, g.vibrancy, g.depth, 0.0];
        let t0 = if blurred { TexId::Quarter } else { TexId::Backdrop };
        if self.set_scissor(g.clip, scale, anchor) {
            self.pass(enc, PipeId::Glass, DstId::Fb, false, &ug, t0, TexId::Half, 6);
        }
        self.scissor = None;
    }

    /// Limit the next passes to `clip` (under the layer's transform). False if nothing of it is on screen.
    fn set_scissor(&mut self, clip: Option<glass_ui::Rect>, scale: f32, anchor: (f32, f32)) -> bool {
        self.scissor = None;
        let Some(c) = clip else { return true };
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let tx = |x: f32| anchor.0 + (x - anchor.0) * scale;
        let ty = |y: f32| anchor.1 + (y - anchor.1) * scale;
        let (x0, y0) = (tx(c.x).floor().clamp(0.0, w), ty(c.y).floor().clamp(0.0, h));
        let (x1, y1) = (tx(c.right()).ceil().clamp(0.0, w), ty(c.bottom()).ceil().clamp(0.0, h));
        if x1 <= x0 || y1 <= y0 {
            return false;
        }
        self.scissor = Some([x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32]);
        true
    }

    /// The wallpaper pixels changed (an animated wallpaper): upload them again on the next frame.
    pub fn wallpaper_changed(&mut self) {
        self.force_upload = true;
    }

    /// Present a client's pixels as the whole frame (fullscreen fast path): upload and blit, no glass or blur passes.
    pub fn render_direct(&mut self, pm: &Pixmap, present_to: Option<(&wgpu::TextureView, wgpu::TextureFormat)>) {
        self.force_upload = true;
        self.render(pm, &[], present_to);
    }
    /// Composite a frame into the internal framebuffer; if `present_to` is given, also draw it to that view and submit.
    pub fn render(&mut self, wallpaper: &Pixmap, layers: &[Layer], present_to: Option<(&wgpu::TextureView, wgpu::TextureFormat)>) {
        self.stats = Stats::default();
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        // a cheap fingerprint of the pixels (sampled) tells us when the wallpaper itself changed, not only its size
        let fp = {
            let d = wallpaper.data();
            let step = (d.len() / 4096).max(1) | 1;
            let mut h: u64 = 1469598103934665603;
            let mut i = 0;
            while i < d.len() {
                h = (h ^ d[i] as u64).wrapping_mul(1099511628211);
                i += step;
            }
            h
        };
        if self.wallpaper_fp != fp || std::mem::take(&mut self.force_upload) {
            self.wallpaper = None;
            self.wallpaper_fp = fp;
        }
        if self.wallpaper.as_ref().map(|t| (t.w, t.h)) != Some((wallpaper.width(), wallpaper.height())) {
            let t = make_tex(&self.gpu.device, wallpaper.width(), wallpaper.height(), wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            self.upload(&t, wallpaper.data());
            self.wallpaper = Some(t);
        }
        // layer pixels -> textures (only layers that drew something)
        if self.layers.len() < layers.len() {
            self.layers.resize_with(layers.len(), || None);
        }
        self.layer_fp.resize(self.layers.len(), 0);
        for (i, l) in layers.iter().enumerate() {
            if !l.drawn {
                continue;
            }
            let (lw, lh) = (l.pm.width(), l.pm.height());
            if self.layers[i].as_ref().map(|t| (t.w, t.h)) != Some((lw, lh)) {
                self.layers[i] = Some(make_tex(&self.gpu.device, lw, lh, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST));
                self.layer_fp[i] = 0;
            }
            let fp = l.key.unwrap_or_else(|| fingerprint(l.pm.data()));
            if self.layer_fp[i] != fp {
                self.upload(self.layers[i].as_ref().unwrap(), l.pm.data());
                self.layer_fp[i] = fp;
            }
        }
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let mut u = Uni::default();
        u.rect = [0.0, 0.0, w, h];
        u.a = [1.0, 0.0, 0.0, 0.0];
        u.e = [w, h, 0.0, 0.0];
        self.pass(&mut enc, PipeId::BlitOpaque, DstId::Fb, true, &u, TexId::Wallpaper, TexId::Dummy, 6);
        for (i, l) in layers.iter().enumerate() {
            for op in &l.ops {
                match op {
                    Op::Shadow { rect, radius, spread, strength, clip } => {
                        let (sc, an) = (l.scale, l.anchor);
                        if !self.set_scissor(*clip, sc, an) {
                            continue; // entirely outside its scrolling area
                        }
                        let rect = glass_ui::Rect::new(an.0 + (rect.x - an.0) * sc, an.1 + (rect.y - an.1) * sc, rect.w * sc, rect.h * sc);
                        let (radius, spread) = (&(radius * sc), &(spread * sc));
                        let base = [rect.x, rect.y + spread * 0.35, rect.w, rect.h];
                        let m = spread * 1.7 + 4.0;
                        let mut us = Uni::default();
                        us.rect = [base[0] - m, base[1] - m, base[2] + 2.0 * m, base[3] + 2.0 * m];
                        us.a = [*radius, *spread, *strength, l.alpha];
                        us.b = base;
                        us.e = [w, h, 0.0, 0.0];
                        self.pass(&mut enc, PipeId::Shadow, DstId::Fb, false, &us, TexId::Dummy, TexId::Dummy, 6);
                        self.scissor = None;
                    }
                    Op::Dim(a) => {
                        let mut ud = Uni::default();
                        ud.rect = [0.0, 0.0, w, h];
                        ud.a = [*a as f32 / 255.0 * l.alpha, 0.0, 0.0, 0.0];
                        ud.e = [w, h, 0.0, 0.0];
                        self.pass(&mut enc, PipeId::Dim, DstId::Fb, false, &ud, TexId::Dummy, TexId::Dummy, 6);
                    }
                    Op::Glass(g) => self.glass_op(&mut enc, g, l.alpha, l.scale, l.anchor),
                }
            }
            if l.drawn {
                let mut ub = Uni::default();
                let (sc, an) = (l.scale, l.anchor);
                ub.rect = [an.0 + (l.origin.0 as f32 - an.0) * sc, an.1 + (l.origin.1 as f32 - an.1) * sc, l.pm.width() as f32 * sc, l.pm.height() as f32 * sc];
                ub.a = [l.alpha, 0.0, 0.0, 0.0];
                ub.e = [w, h, 0.0, 0.0];
                self.pass(&mut enc, PipeId::Blit, DstId::Fb, false, &ub, TexId::Layer(i), TexId::Dummy, 6);
            }
        }
        if let Some((view, format)) = present_to {
            self.ensure_present(format);
            let mut up = Uni::default();
            up.e = [w, h, 0.0, 0.0];
            self.pass(&mut enc, PipeId::Present, DstId::External(view as *const _), false, &up, TexId::Fb, TexId::Dummy, 3);
        }
        self.gpu.queue.submit([enc.finish()]);
    }

    /// Read the composited framebuffer back as tightly packed RGBA8 (for screenshots and tests).
    pub fn read_fb(&self) -> Vec<u8> {
        let (w, h) = self.size;
        let pitch = (w * 4).div_ceil(256) * 256;
        let size = (pitch * h) as u64;
        let kept = self.readback.borrow_mut().take().filter(|b| b.size() == size);
        let buf = kept.unwrap_or_else(|| self.gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false }));
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.fb.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.gpu.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        self.gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let data = slice.get_mapped_range().expect("range");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            out.extend_from_slice(&data[y * pitch as usize..y * pitch as usize + (w * 4) as usize]);
        }
        drop(data);
        buf.unmap();
        *self.readback.borrow_mut() = Some(buf);
        out
    }

    /// Block until the GPU finished (for honest timing).
    pub fn wait_idle(&self) {
        let _ = self.gpu.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[derive(Clone, Copy)]
enum PipeId {
    Blit,
    BlitOpaque,
    Shadow,
    Dim,
    Down,
    Blur,
    Glass,
    Present,
}
#[derive(Clone, Copy)]
enum DstId {
    Fb,
    Half,
    Half2,
    Quarter,
    Quarter2,
    External(*const wgpu::TextureView),
}
#[derive(Clone, Copy)]
enum TexId {
    Dummy,
    Fb,
    Backdrop,
    Half,
    Half2,
    Quarter,
    Quarter2,
    Wallpaper,
    Layer(usize),
}

/// A fast 64-bit fingerprint of every byte (to notice that a layer did not change).
fn fingerprint(d: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325 ^ d.len() as u64;
    let mut chunks = d.chunks_exact(8);
    for c in &mut chunks {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95);
    }
    for &b in chunks.remainder() {
        h = (h.rotate_left(5) ^ b as u64).wrapping_mul(0x517cc1b727220a95);
    }
    h | 1
}
