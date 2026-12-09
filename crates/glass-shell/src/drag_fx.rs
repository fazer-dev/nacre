//! What a window does while it is carried: the choices in Settings > Animations. A child module of `desktop`.
use super::*;
use glass_ui::anim::{Spring, SPRING_SMOOTH};

pub const BOUNCE: usize = 0;
pub const LIFT: usize = 1;
pub const FLOAT: usize = 2;
pub const ELASTIC: usize = 3;
pub const CLEAR: usize = 4;
pub const SHRINK: usize = 5;
pub const STILL: usize = 6;
pub const NAMES: [&str; 7] = ["Bounce", "Lift", "Float", "Elastic", "See-through", "Shrink", "None"];
pub fn about(i: usize) -> &'static str {
    match i {
        BOUNCE => "Stretches a little as you move it",
        LIFT => "Comes forward and casts a deeper shadow",
        FLOAT => "Glides after the pointer and settles",
        ELASTIC => "Springs after the pointer, past it and back",
        CLEAR => "Turns see-through so you can look behind it",
        SHRINK => "Draws itself in while you hold it",
        _ => "Moves exactly with the pointer",
    }
}

/// The window being carried (or just let go and still settling).
pub struct DragFx {
    pub id: u32,
    /// 0 lying down, 1 held.
    pub held: Spring,
    /// Where it is drawn, following where it is.
    pub x: Spring,
    pub y: Spring,
}

/// How window drawing changes this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub alpha: f32,
    /// Strength of the extra shadow, 0 to 1.
    pub lifted: f32,
}
const PLAIN: Look = Look { dx: 0.0, dy: 0.0, scale: 1.0, alpha: 1.0, lifted: 0.0 };

impl Desktop {
    /// Follow the window being carried. True while something is still moving.
    pub(super) fn step_drag_fx(&mut self, dt_ms: f32, instant: bool) -> bool {
        let effect = self.settings.anim_drag;
        let carried = self.drag.as_ref().filter(|d| matches!(d.kind, DragKind::Move { .. })).map(|d| d.id);
        if let Some(id) = carried.filter(|id| self.drag_fx.as_ref().is_none_or(|f| f.id != *id)) {
            if let Some(w) = self.windows.iter().find(|w| w.id == id) {
                let follow = if effect == ELASTIC { (22.0, 0.45) } else { (20.0, 1.0) };
                self.drag_fx = Some(DragFx { id, held: Spring::new(0.0, SPRING_SMOOTH), x: Spring::new(w.rect.x, follow), y: Spring::new(w.rect.y, follow) });
            }
        }
        let Some(fx) = self.drag_fx.as_mut() else { return false };
        let Some(w) = self.windows.iter().find(|w| w.id == fx.id) else {
            self.drag_fx = None;
            return false;
        };
        fx.held.target = if carried == Some(fx.id) { 1.0 } else { 0.0 };
        (fx.x.target, fx.y.target) = (w.rect.x, w.rect.y);
        // a window that changed shape under the pointer (restored, snapped) does not fly across the screen to get there
        let jumped = carried.is_none() && ((fx.x.x - w.rect.x).abs() > 160.0 || (fx.y.x - w.rect.y).abs() > 160.0);
        for s in [&mut fx.held, &mut fx.x, &mut fx.y] {
            s.step(dt_ms, instant || jumped);
        }
        let moving = fx.held.animating() || fx.x.animating() || fx.y.animating();
        if carried != Some(fx.id) && !moving {
            self.drag_fx = None;
        }
        moving
    }
    /// How window `id` is to be drawn.
    pub fn drag_look(&self, id: u32) -> Look {
        let Some(fx) = self.drag_fx.as_ref().filter(|f| f.id == id) else { return PLAIN };
        let held = fx.held.unit();
        match self.settings.anim_drag {
            BOUNCE => Look { scale: self.drag_stretch.x, ..PLAIN },
            LIFT => Look { scale: 1.0 + 0.025 * held, lifted: held, ..PLAIN },
            FLOAT | ELASTIC => Look { dx: fx.x.x - fx.x.target, dy: fx.y.x - fx.y.target, ..PLAIN },
            CLEAR => Look { alpha: 1.0 - 0.45 * held, ..PLAIN },
            SHRINK => Look { scale: 1.0 - 0.06 * held, lifted: held * 0.6, ..PLAIN },
            _ => PLAIN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::canvas::Canvas;

    #[test]
    fn each_dragging_effect_does_its_own_thing_and_settles() {
        let dir = std::env::temp_dir().join(format!("nacre-dragfx-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        for effect in 0..NAMES.len() {
            let mut d = Desktop::new(1280, 800, Settings { anim_drag: effect, ..Default::default() });
            let mut c = Canvas::new(1280, 800);
            d.open_external_for_test("some.app", "Window");
            for _ in 0..40 {
                d.frame(16.0, &mut c);
            }
            let id = d.windows.last().unwrap().id;
            assert_eq!(d.drag_look(id), PLAIN);
            let r = d.windows.last().unwrap().rect;
            d.pointer_move(r.x + r.w / 2.0, r.y + 14.0);
            d.frame(600.0, &mut c);
            d.pointer_button(true);
            d.frame(16.0, &mut c);
            let mut seen = vec![];
            for k in 1..=14 {
                d.pointer_move(r.x + r.w / 2.0 + k as f32 * 18.0, r.y + 14.0 + k as f32 * 4.0);
                d.frame(16.0, &mut c);
                seen.push(d.drag_look(id));
            }
            let last = *seen.last().unwrap();
            let ok = match effect {
                BOUNCE => seen.iter().any(|l| l.scale > 1.005),
                LIFT => last.scale > 1.01 && last.lifted > 0.5,
                FLOAT | ELASTIC => seen.iter().any(|l| l.dx < -10.0),
                CLEAR => last.alpha < 0.75,
                SHRINK => last.scale < 0.97,
                _ => seen.iter().all(|l| *l == PLAIN),
            };
            assert!(ok, "{}: {last:?}", NAMES[effect]);
            let rect = d.windows.last().unwrap().rect;
            assert!((rect.x - r.x - 252.0).abs() < 1.0, "the window itself goes where it is carried: {rect:?}");
            d.pointer_button(false);
            let mut furthest = 0.0f32;
            for _ in 0..150 {
                d.frame(16.0, &mut c);
                furthest = furthest.max(d.drag_look(id).dx);
            }
            if effect == ELASTIC {
                assert!(furthest > 2.0, "it overshoots: {furthest}");
            }
            if effect == FLOAT {
                assert!(furthest < 1.0, "it does not overshoot: {furthest}");
            }
            assert!(d.drag_look(id) == PLAIN && d.drag_fx.is_none(), "{}: at rest again", NAMES[effect]);
            assert_eq!(d.windows.last().unwrap().rect, rect);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The layers of one frame, recorded as the GPU path records them.
    fn record(d: &mut Desktop, c: &mut Canvas) -> Vec<glass_ui::canvas::Layer> {
        c.begin_recording();
        d.frame(16.0, c);
        c.end_layer();
        std::mem::take(&mut c.layers)
    }
    fn same(a: &[glass_ui::canvas::Layer], b: &[glass_ui::canvas::Layer]) -> Result<(), String> {
        if a.len() != b.len() {
            return Err(format!("{} layers against {}", a.len(), b.len()));
        }
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            let what = (x.origin, x.drawn, x.alpha, x.scale, x.anchor, &x.ops, x.surface) == (y.origin, y.drawn, y.alpha, y.scale, y.anchor, &y.ops, y.surface);
            let px = x.pm.data().chunks(4).zip(y.pm.data().chunks(4)).filter(|(p, q)| p != q).count();
            // a desktop-drawn window is not quite still from frame to frame by itself (its controls' fades go on), and a
            // kept drawing is a few frames old: a handful of faint pixels may differ, nothing more
            if !what || x.pm.data().len() != y.pm.data().len() || px * 100 > x.pm.data().len() / 4 {
                return Err(format!("layer {i}: {:?} / {:?}, ops equal {}, {px} pixels differ", (x.origin, x.drawn, x.alpha, x.scale, x.anchor, x.surface), (y.origin, y.drawn, y.alpha, y.scale, y.anchor, y.surface), x.ops == y.ops));
            }
        }
        Ok(())
    }

    #[test]
    fn while_a_window_is_carried_unchanged_windows_are_put_down_again_as_if_drawn() {
        let dir = std::env::temp_dir().join(format!("nacre-dragkeep-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        for carry_settings in [false, true] {
            let mut d = Desktop::new(1280, 800, Settings { anim_drag: STILL, ..Default::default() });
            let mut c = Canvas::new(1280, 800);
            d.open_app(AppKind::Settings);
            d.open_external_for_test("some.app", "Window");
            for _ in 0..40 {
                let l = record(&mut d, &mut c);
                c.recycle(l);
            }
            let i = d.windows.iter().rposition(|w| matches!(w.app, AppKind::Settings) == carry_settings).unwrap();
            let r = d.windows[i].rect;
            let (x, y) = (r.x + r.w / 2.0, r.y + 14.0);
            d.pointer_move(x, y);
            d.frame(600.0, &mut c);
            d.pointer_button(true);
            let before = d.windows_reused;
            let mut at = (x, y);
            for k in 1..=12 {
                // a touchpad's way: fractions of a pixel
                at = (x + k as f32 * 7.37, y + k as f32 * 3.11);
                d.pointer_move(at.0, at.1);
                let l = record(&mut d, &mut c);
                c.recycle(l);
            }
            assert!(d.moving_window());
            assert!(d.windows_reused - before >= 10, "kept drawings were used: {}", d.windows_reused - before);
            d.pointer_move(at.0 + 5.5, at.1 + 0.5);
            let kept = record(&mut d, &mut c);
            let used = d.windows_reused;
            d.forget_window_drawings();
            let fresh = record(&mut d, &mut c);
            assert_eq!(d.windows_reused, used, "the second frame drew everything");
            if let Err(e) = same(&kept, &fresh) {
                panic!("carrying {}: a kept drawing differs from a fresh one: {e}", if carry_settings { "Settings" } else { "an app" });
            }
            // whole pixels: the carried window's layer starts where the window is, rounded
            let w = d.windows.iter().find(|w| w.id == d.windows[d.windows.len() - 1].id).unwrap().rect;
            assert!(fresh.iter().any(|l| l.origin == ((w.x.round() - 3.0) as i32, (w.y.round() - 3.0) as i32)), "a layer at the rounded place of {w:?}");
            d.pointer_button(false);
            let l = record(&mut d, &mut c);
            c.recycle(l);
            assert!(!d.moving_window());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
