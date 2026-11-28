//! What is hidden behind solid windows, so it need not be drawn or kept up to date. Glass (see-through) windows hide
//! nothing: what is behind them shows through.
use super::*;

/// Is `r` completely inside the union of `covers`?
pub fn covered(r: Rect, covers: &[Rect]) -> bool {
    let mut left = vec![r];
    for c in covers {
        let mut next = vec![];
        for p in left {
            let (x0, y0, x1, y1) = (p.x.max(c.x), p.y.max(c.y), p.right().min(c.right()), p.bottom().min(c.bottom()));
            if x1 <= x0 || y1 <= y0 {
                next.push(p);
                continue;
            }
            // the parts of the piece around the overlap
            for q in [Rect::new(p.x, p.y, p.w, y0 - p.y), Rect::new(p.x, y1, p.w, p.bottom() - y1), Rect::new(p.x, y0, x0 - p.x, y1 - y0), Rect::new(x1, y0, p.right() - x1, y1 - y0)] {
                if q.w > 0.5 && q.h > 0.5 {
                    next.push(q);
                }
            }
        }
        left = next;
        if left.is_empty() {
            return true;
        }
    }
    false
}

/// Glass's own applications are drawn see-through unless the user chose solid surfaces.
fn glass_app(app_id: &str) -> bool {
    app_id.starts_with("glass-")
}

impl Desktop {
    /// The areas of the screen that solid windows hide.
    pub fn opaque_rects(&self) -> Vec<Rect> {
        let solid_frames = self.tokens.opaque || self.tokens.high_contrast;
        // rounded corners show what is behind them
        let corner = (self.tokens.radius_window * 0.3).ceil();
        self.windows
            .iter()
            .filter(|w| !w.closing && !w.minimized && w.open.x >= 0.99)
            .filter_map(|w| match w.app {
                AppKind::External(id) => {
                    let e = self.externals.get(&id)?;
                    e.pm.as_ref()?;
                    if w.fs_restore.is_some() {
                        return (e.opaque && !glass_app(&e.app_id)).then_some(w.rect);
                    }
                    if solid_frames && !e.csd {
                        return Some(w.rect.inset(corner));
                    }
                    if !e.opaque || glass_app(&e.app_id) {
                        return None;
                    }
                    let r = w.rect;
                    // a maximized or split solid app counts with its title bar: it is thin, and nothing readable
                    // shows through it
                    if w.restore.is_some() {
                        return Some(r.inset(corner));
                    }
                    Some(if e.csd { r.inset(corner) } else { Rect::new(r.x + ext_pad(), r.y + title_h(), (r.w - 2.0 * ext_pad()).max(0.0), (r.h - title_h() - ext_pad()).max(0.0)) })
                }
                _ => solid_frames.then(|| w.rect.inset(corner)),
            })
            .collect()
    }
    /// The compositor's word on whether an application's window is fully solid.
    pub fn set_external_opaque(&mut self, id: u32, on: bool) {
        if let Some(e) = self.externals.get_mut(&id) {
            e.opaque = on;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covered_by_one_or_several() {
        let r = Rect::new(100.0, 100.0, 200.0, 100.0);
        assert!(!covered(r, &[]));
        assert!(covered(r, &[Rect::new(0.0, 0.0, 500.0, 500.0)]));
        assert!(!covered(r, &[Rect::new(0.0, 0.0, 250.0, 500.0)]));
        // two windows side by side, then with a gap between them
        assert!(covered(r, &[Rect::new(0.0, 0.0, 200.0, 500.0), Rect::new(200.0, 0.0, 200.0, 500.0)]));
        assert!(!covered(r, &[Rect::new(0.0, 0.0, 195.0, 500.0), Rect::new(205.0, 0.0, 200.0, 500.0)]));
        // four overlapping pieces
        assert!(covered(r, &[Rect::new(90.0, 90.0, 120.0, 60.0), Rect::new(200.0, 90.0, 120.0, 60.0), Rect::new(90.0, 140.0, 120.0, 70.0), Rect::new(200.0, 140.0, 120.0, 70.0)]));
        assert!(!covered(r, &[Rect::new(100.0, 100.0, 200.0, 99.0)]));
    }
}
