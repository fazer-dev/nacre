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
}
