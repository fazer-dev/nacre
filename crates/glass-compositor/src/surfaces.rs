//! Surface trees: turning client buffers (root surfaces, subsurfaces, popups, cursors) into pixels for the shell.
use smithay::{
    reexports::wayland_server::{
        protocol::{wl_buffer::WlBuffer, wl_shm, wl_surface::WlSurface},
    },
    wayland::{
        compositor::{get_parent, with_surface_tree_downward, SubsurfaceCachedState, TraversalAction},
        shm::with_buffer_contents,
    },
};

/// Premultiplied RGBA pixels of one surface.
#[derive(Clone, Debug)]
pub struct Pix {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Buffer pixels per logical unit: the wl_surface buffer scale, or the ratio a viewport gives (fractional scaling).
    pub scale: f32,
}

impl Pix {
    /// The surface's size in logical units.
    pub fn logical(&self) -> (i32, i32) {
        let s = self.scale.max(0.01);
        ((self.w as f32 / s).round() as i32, (self.h as f32 / s).round() as i32)
    }
}

/// Buffer pixels per logical unit of a `w` x `h` buffer shown `dst` units large. A buffer drawn for the desktop's own
/// scale (within the pixel that rounding may cost) is exactly at that scale, so it reaches the screen pixel for pixel.
pub fn density((w, h): (u32, u32), dst: (i32, i32), preferred: f32) -> f32 {
    let fits = |buffer: u32, units: i32| (units as f32 * preferred - buffer as f32).abs() <= 1.0;
    if fits(w, dst.0) && fits(h, dst.1) {
        preferred
    } else {
        w as f32 / dst.0.max(1) as f32
    }
}

/// Glass's own apps draw see-through surfaces but their toolkit only offers opaque (X) buffers, so they put premultiplied
/// alpha in the unused X byte, and it is honoured for them only.
pub const ALPHA_IN_X_APPS: [&str; 22] = ["glass-clocks", "glass-calc", "glass-keyring", "glass-welcome", "glass-remote", "glass-ssh", "glass-sync", "glass-sound-studio", "glass-firewall", "glass-iso-builder", "glass-claude", "glass-print", "glass-software", "glass-feedback", "glass-installer", "glass-files", "glass-photos", "glass-viewer", "glass-reader", "glass-editor", "glass-calendar", "glass-markdown"];

/// Copy a wl_shm buffer into premultiplied RGBA (Argb8888 / Xrgb8888 and the 8-bit-per-channel variants).
/// `x_is_alpha`: treat the X byte of an X format as alpha (see [`ALPHA_IN_X_APPS`]).
pub fn read_shm(buf: &WlBuffer, x_is_alpha: bool) -> Option<Pix> {
    with_buffer_contents(buf, |ptr, len, d| {
        let (w, h, stride, off) = (d.width.max(0) as usize, d.height.max(0) as usize, d.stride.max(0) as usize, d.offset.max(0) as usize);
        if w == 0 || h == 0 || off + stride * (h - 1) + w * 4 > len {
            return None;
        }
        // (byte index of R, G, B, A within a pixel) for the formats we accept; X formats have no alpha
        let (r, g, b, a, opaque) = match d.format {
            wl_shm::Format::Argb8888 => (2, 1, 0, 3, false),
            wl_shm::Format::Xrgb8888 => (2, 1, 0, 3, true),
            wl_shm::Format::Abgr8888 => (0, 1, 2, 3, false),
            wl_shm::Format::Xbgr8888 => (0, 1, 2, 3, true),
            _ => return None,
        };
        let opaque = opaque && !x_is_alpha;
        let src = unsafe { std::slice::from_raw_parts(ptr, len) };
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            let row = &src[off + y * stride..off + y * stride + w * 4];
            let dst = &mut out[y * w * 4..(y + 1) * w * 4];
            // whole pixels at a time (full-screen windows are read every frame)
            for (d, s) in dst.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                d.copy_from_slice(&[s[r], s[g], s[b], if opaque { 255 } else { s[a] }]);
            }
        }
        Some(Pix { w: w as u32, h: h as u32, rgba: out, scale: 1.0 })
    })
    .ok()
    .flatten()
}

/// Copy a linear single-plane dmabuf (GPU-rendered client buffers: Vulkan/EGL on Wayland) into premultiplied RGBA.
/// The buffer is mapped, synchronised with the GPU for reading, copied and unmapped; tiled/compressed layouts are not
/// offered to clients (only LINEAR is advertised), so this is the only layout we see.
pub fn read_dmabuf(d: &smithay::backend::allocator::dmabuf::Dmabuf) -> Option<Pix> {
    use smithay::backend::allocator::{
        dmabuf::{DmabufMappingMode, DmabufSyncFlags},
        Buffer, Fourcc,
    };
    if d.num_planes() != 1 {
        return None;
    }
    let (w, h) = (d.width().max(0) as usize, d.height().max(0) as usize);
    let stride = d.strides().next()? as usize;
    let (r, g, b, a, opaque) = match d.format().code {
        Fourcc::Argb8888 => (2, 1, 0, 3, false),
        Fourcc::Xrgb8888 => (2, 1, 0, 3, true),
        Fourcc::Abgr8888 => (0, 1, 2, 3, false),
        Fourcc::Xbgr8888 => (0, 1, 2, 3, true),
        _ => return None,
    };
    if w == 0 || h == 0 || stride < w * 4 {
        return None;
    }
    let map = d.map_plane(0, DmabufMappingMode::READ).ok()?;
    let _ = d.sync_plane(0, DmabufSyncFlags::START | DmabufSyncFlags::READ);
    let src: &[u8] = unsafe { std::slice::from_raw_parts(map.ptr() as *const u8, map.length()) };
    if src.len() < stride * (h - 1) + w * 4 {
        let _ = d.sync_plane(0, DmabufSyncFlags::END | DmabufSyncFlags::READ);
        return None;
    }
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let row = &src[y * stride..y * stride + w * 4];
        let dst = &mut out[y * w * 4..(y + 1) * w * 4];
        for x in 0..w {
            let o = x * 4;
            dst[o] = row[o + r];
            dst[o + 1] = row[o + g];
            dst[o + 2] = row[o + b];
            dst[o + 3] = if opaque { 255 } else { row[o + a] };
        }
    }
    let _ = d.sync_plane(0, DmabufSyncFlags::END | DmabufSyncFlags::READ);
    Some(Pix { w: w as u32, h: h as u32, rgba: out, scale: 1.0 })
}

/// The root of the subsurface tree containing `s`.
pub fn root_of(s: &WlSurface) -> WlSurface {
    let mut cur = s.clone();
    while let Some(p) = get_parent(&cur) {
        cur = p;
    }
    cur
}

/// Every surface of a tree with its offset from the root, bottom-most first (painter's order).
pub fn tree_bottom_up(root: &WlSurface) -> Vec<(WlSurface, (i32, i32))> {
    let mut v: Vec<(WlSurface, (i32, i32))> = vec![];
    let own = |s: &WlSurface, states: &smithay::wayland::compositor::SurfaceData| -> (i32, i32) {
        if s == root {
            (0, 0)
        } else {
            let mut g = states.cached_state.get::<SubsurfaceCachedState>();
            let l = g.current().location;
            (l.x, l.y)
        }
    };
    with_surface_tree_downward(
        root,
        (0i32, 0i32),
        |s, st, parent| {
            let o = own(s, st);
            TraversalAction::DoChildren((parent.0 + o.0, parent.1 + o.1))
        },
        |s, st, parent| {
            let o = own(s, st);
            v.push((s.clone(), (parent.0 + o.0, parent.1 + o.1)));
        },
        |_, _, _| true,
    );
    v.reverse(); // the traversal visits top-most first
    v
}

/// The part of `p` inside the rectangle (x, y, w, h), clamped to the image. None if nothing is left.
pub fn crop(p: &Pix, x: i32, y: i32, w: i32, h: i32) -> Option<Pix> {
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = ((x + w).min(p.w as i32), (y + h).min(p.h as i32));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (cw, ch) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut out = Vec::with_capacity(cw * ch * 4);
    for row in y0 as usize..y1 as usize {
        let s = (row * p.w as usize + x0 as usize) * 4;
        out.extend_from_slice(&p.rgba[s..s + cw * 4]);
    }
    Some(Pix { w: cw as u32, h: ch as u32, rgba: out, scale: p.scale })
}

/// `p` at another size (nearest pixel): a subsurface drawn at a different density than its window.
pub fn resample(p: &Pix, w: u32, h: u32, scale: f32) -> Pix {
    let (w, h) = (w.max(1), h.max(1));
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h as u64 {
        let row = (y * p.h as u64 / h as u64) as usize * p.w as usize;
        for x in 0..w as u64 {
            let i = (row + (x * p.w as u64 / w as u64) as usize) * 4;
            out.extend_from_slice(&p.rgba[i..i + 4]);
        }
    }
    Pix { w, h, rgba: out, scale }
}

/// Source-over `src` (premultiplied) onto `dst` at (ox, oy), clipped to dst.
pub fn blit_over(dst: &mut Pix, src: &Pix, ox: i32, oy: i32) {
    for sy in 0..src.h as i32 {
        let dy = oy + sy;
        if dy < 0 || dy >= dst.h as i32 {
            continue;
        }
        for sx in 0..src.w as i32 {
            let dx = ox + sx;
            if dx < 0 || dx >= dst.w as i32 {
                continue;
            }
            let si = ((sy as u32 * src.w + sx as u32) * 4) as usize;
            let di = ((dy as u32 * dst.w + dx as u32) * 4) as usize;
            let sa = src.rgba[si + 3] as u32;
            if sa == 0 {
                continue;
            }
            if sa == 255 {
                dst.rgba[di..di + 4].copy_from_slice(&src.rgba[si..si + 4]);
                continue;
            }
            let inv = 255 - sa;
            for k in 0..4 {
                dst.rgba[di + k] = (src.rgba[si + k] as u32 + dst.rgba[di + k] as u32 * inv / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_takes_the_window_geometry_out_of_a_bigger_buffer() {
        let mut rgba = vec![0u8; 6 * 4 * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&[i as u8, 0, 0, 255]);
        }
        let p = Pix { w: 6, h: 4, rgba, scale: 1.0 };
        let c = crop(&p, 1, 1, 3, 2).unwrap();
        assert_eq!((c.w, c.h), (3, 2));
        assert_eq!(c.rgba[0], 7, "pixel (1,1) is index 1*6+1");
        assert_eq!(c.rgba[(1 * 3 + 2) * 4], 15, "pixel (3,2) is index 2*6+3");
        let edge = crop(&p, 4, 2, 10, 10).unwrap();
        assert_eq!((edge.w, edge.h), (2, 2), "clamped to the buffer");
        assert!(crop(&p, 6, 0, 2, 2).is_none() && crop(&p, 0, 0, 0, 5).is_none());
    }

    #[test]
    fn blit_composites_premultiplied_pixels() {
        let mut dst = Pix { w: 2, h: 1, rgba: vec![0, 0, 100, 255, 0, 0, 100, 255], scale: 1.0 };
        // half-transparent premultiplied red over blue
        let src = Pix { w: 1, h: 1, rgba: vec![128, 0, 0, 128], scale: 1.0 };
        blit_over(&mut dst, &src, 0, 0);
        assert_eq!(&dst.rgba[0..4], &[128, 0, 49, 255][..], "red 128 + blue 100*127/255=49");
        assert_eq!(&dst.rgba[4..8], &[0, 0, 100, 255], "second pixel untouched");
        // fully opaque replaces, off-canvas is clipped
        blit_over(&mut dst, &Pix { w: 2, h: 1, rgba: vec![9, 9, 9, 255, 9, 9, 9, 255], scale: 1.0 }, 1, 0);
        assert_eq!(&dst.rgba[4..8], &[9, 9, 9, 255]);
        blit_over(&mut dst, &src, -5, -5);
        blit_over(&mut dst, &src, 10, 10);
    }
    #[test]
    fn a_fractionally_scaled_buffer_is_measured_by_its_viewport() {
        // 1080p at 150%, 1440p at 125%, 4K at 175% (where rounding costs half a pixel): exactly the desktop's scale
        for (buffer, units, scale) in [((1920, 1080), (1280, 720), 1.5), ((2560, 1440), (2048, 1152), 1.25), ((3840, 2160), (2194, 1234), 1.75)] {
            assert_eq!(density(buffer, units, scale), scale, "{buffer:?}");
            assert_eq!(Pix { w: buffer.0, h: buffer.1, rgba: vec![], scale }.logical(), units);
        }
        // a buffer drawn for another scale keeps its own
        assert_eq!(density((600, 400), (300, 200), 1.5), 2.0);
        let big = resample(&Pix { w: 2, h: 1, rgba: vec![1, 1, 1, 255, 2, 2, 2, 255], scale: 1.0 }, 4, 2, 2.0);
        assert_eq!((big.w, big.h, big.rgba.iter().step_by(4).copied().collect::<Vec<_>>()), (4, 2, vec![1, 1, 2, 2, 1, 1, 2, 2]));
    }
}
