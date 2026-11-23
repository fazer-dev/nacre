//! glass-gpu: the GPU compositor. CPU code draws UI content into layers (glass-ui `Canvas` in recording mode);
//! this crate composites them with the liquid-glass shaders (blur chain, refraction + dispersion, adaptive
//! legibility tint, specular, shadows) via wgpu (Vulkan / Metal / DX12 / GL).
mod renderer;
pub use renderer::{Renderer, FB_FORMAT};

pub const SHADER: &str = include_str!("compose.wgsl");

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: wgpu::AdapterInfo,
}
impl Gpu {
    pub fn describe(&self) -> String {
        format!("{} ({:?}, driver {} {})", self.info.name, self.info.backend, self.info.driver, self.info.driver_info)
    }
    pub fn is_software(&self) -> bool {
        self.info.device_type == wgpu::DeviceType::Cpu
    }
}

fn rank(info: &wgpu::AdapterInfo) -> u32 {
    let t = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 9,
    };
    t * 10 + if info.backend == wgpu::Backend::Vulkan { 0 } else { 1 }
}

/// Every adapter the system exposes and what happened when we tried to use it (kept as evidence).
pub struct AdapterAttempt {
    pub name: String,
    pub device_type: String,
    pub backend: String,
    pub driver: String,
    pub result: Result<Gpu, String>,
}

/// Try adapters best-first (discrete, integrated, ...); software adapters only when `allow_software`.
/// With a surface, only adapters that can present to it are tried.
pub fn open_gpu(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>, allow_software: bool) -> (Vec<AdapterAttempt>, Option<(Gpu, wgpu::Adapter)>) {
    let mut adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    adapters.sort_by_key(|a| rank(&a.get_info()));
    let mut attempts = vec![];
    let mut chosen = None;
    for a in adapters {
        let info = a.get_info();
        let note = |r: Result<Gpu, String>| AdapterAttempt { name: info.name.clone(), device_type: format!("{:?}", info.device_type), backend: format!("{:?}", info.backend), driver: format!("{} {}", info.driver, info.driver_info), result: r };
        if info.device_type == wgpu::DeviceType::Cpu && !allow_software {
            attempts.push(note(Err("software adapter skipped (CPU rendering is faster than software Vulkan; set GLASS_GPU=force to use it)".into())));
            continue;
        }
        if let Some(s) = surface {
            if !a.is_surface_supported(s) {
                attempts.push(note(Err("cannot present to this window".into())));
                continue;
            }
        }
        match pollster::block_on(a.request_device(&wgpu::DeviceDescriptor::default())) {
            Ok((device, queue)) => {
                if chosen.is_none() {
                    chosen = Some((Gpu { device, queue, info: info.clone() }, a.clone()));
                    attempts.push(note(Err("selected".into())));
                } else {
                    attempts.push(note(Err("available (not selected)".into())));
                }
            }
            Err(e) => attempts.push(note(Err(e.to_string()))),
        }
    }
    (attempts, chosen)
}
