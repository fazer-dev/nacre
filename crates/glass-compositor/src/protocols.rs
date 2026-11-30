//! Fractional scaling (offered always), and the protocols GPU applications and games expect, available when the GPU
//! compositor runs: explicit and implicit buffer synchronisation, presentation timing, single-pixel buffers, content type,
//! keyboard-shortcut inhibiting, pointer gestures and the Xwayland keyboard grab.
use super::*;
use smithay::{
    delegate_content_type, delegate_drm_syncobj, delegate_fractional_scale, delegate_keyboard_shortcuts_inhibit, delegate_pointer_gestures, delegate_presentation, delegate_single_pixel_buffer, delegate_viewporter, delegate_xwayland_keyboard_grab,
    desktop::utils::{take_presentation_feedback_surface_tree, OutputPresentationFeedback},
    reexports::{calloop::Interest, wayland_protocols::wp::presentation_time::server::wp_presentation_feedback},
    wayland::{
        compositor::{add_blocker, add_pre_commit_hook},
        content_type::ContentTypeState,
        dmabuf::get_dmabuf,
        drm_syncobj::{DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState},
        fractional_scale::{with_fractional_scale, FractionalScaleHandler},
        keyboard_shortcuts_inhibit::{KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor},
        pointer_gestures::PointerGesturesState,
        presentation::{PresentationState, Refresh},
        single_pixel_buffer::SinglePixelBufferState,
        xwayland_keyboard_grab::{XWaylandKeyboardGrabHandler, XWaylandKeyboardGrabState},
    },
};

/// Kept alive for as long as the globals should exist.
#[allow(dead_code)]
pub struct GpuProtocols {
    presentation: PresentationState,
    single_pixel: SinglePixelBufferState,
    content_type: ContentTypeState,
    shortcuts: KeyboardShortcutsInhibitState,
    gestures: PointerGesturesState,
    x_grab: XWaylandKeyboardGrabState,
}

impl GpuProtocols {
    pub fn new(dh: &DisplayHandle) -> GpuProtocols {
        GpuProtocols {
            // CLOCK_MONOTONIC
            presentation: PresentationState::new::<State>(dh, 1),
            single_pixel: SinglePixelBufferState::new::<State>(dh),
            content_type: ContentTypeState::new::<State>(dh),
            shortcuts: KeyboardShortcutsInhibitState::new::<State>(dh),
            gestures: PointerGesturesState::new::<State>(dh),
            x_grab: XWaylandKeyboardGrabState::new::<State>(dh),
        }
    }
}

impl State {
    /// Tell every surface the scale the desktop is drawn at now.
    pub(super) fn prefer_scale(&self) {
        let scale = self.ui_scale;
        let roots = self.toplevels.iter().map(|e| e.toplevel.wl_surface().clone()).chain(self.popup_list.iter().map(|p| p.1.wl_surface().clone()));
        for root in roots {
            for (surface, _) in tree_bottom_up(&root) {
                with_states(&surface, |st| with_fractional_scale(st, |f| f.set_preferred_scale(scale)));
            }
        }
    }
    /// Do not apply a commit before the GPU has finished drawing its buffer: wait on the client's explicit sync point,
    /// or on the buffer's implicit fence.
    pub(super) fn add_sync_hook(surface: &WlSurface) {
        add_pre_commit_hook::<State, _>(surface, |state, _dh, surface| {
            let (acquire, dmabuf) = with_states(surface, |st| {
                let acquire = st.cached_state.get::<DrmSyncobjCachedState>().pending().acquire_point.clone();
                let dmabuf = match st.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref() {
                    Some(BufferAssignment::NewBuffer(b)) => get_dmabuf(b).cloned().ok(),
                    _ => None,
                };
                (acquire, dmabuf)
            });
            let Some(dmabuf) = dmabuf else { return };
            let Some(client) = surface.client() else { return };
            let cleared = move |data: &mut State| {
                let dh = data.dh.clone();
                data.client_compositor_state(&client).blocker_cleared(data, &dh);
            };
            if let Some(point) = acquire {
                if let Ok((blocker, source)) = point.generate_blocker() {
                    let cleared = cleared.clone();
                    if state.loop_handle.insert_source(source, move |_, _, data| { cleared(data); Ok(()) }).is_ok() {
                        add_blocker(surface, blocker);
                        return;
                    }
                }
            }
            if let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) {
                if state.loop_handle.insert_source(source, move |_, _, data| { cleared(data); Ok(()) }).is_ok() {
                    add_blocker(surface, blocker);
                }
            }
        });
    }
    /// Tell clients that asked when their frame reached the screen (games pace themselves with this).
    pub(super) fn send_presented(&mut self, seq: u64, flags: wp_presentation_feedback::Kind) {
        if self.protocols.is_none() {
            return;
        }
        let output = self._output.clone();
        let mut feedback = OutputPresentationFeedback::new(&output);
        let roots: Vec<WlSurface> = self.toplevels.iter().map(|e| e.toplevel.wl_surface().clone()).chain(self.x_wins.iter().filter_map(|x| x.win.wl_surface())).collect();
        for root in roots {
            take_presentation_feedback_surface_tree(&root, &mut feedback, |_, _| Some(output.clone()), |_, _| flags);
        }
        let now = smithay::utils::Clock::<smithay::utils::Monotonic>::new().now();
        let refresh = output.current_mode().map(|m| std::time::Duration::from_secs_f64(1000.0 / m.refresh.max(1) as f64));
        feedback.presented(now, refresh.map(Refresh::fixed).unwrap_or(Refresh::Unknown), seq, flags);
    }
}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let scale = self.ui_scale;
        with_states(&surface, |st| with_fractional_scale(st, |f| f.set_preferred_scale(scale)));
    }
}
impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.syncobj.as_mut()
    }
}
impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.protocols.as_mut().expect("shortcut inhibiting is only offered with the GPU protocols").shortcuts
    }
    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        // games and remote desktops take the keyboard; Nacre keeps Ctrl+Alt (see the key handling)
        inhibitor.activate();
    }
}
impl XWaylandKeyboardGrabHandler for State {
    fn keyboard_focus_for_xsurface(&self, surface: &WlSurface) -> Option<WlSurface> {
        self.x_surface_win.contains_key(&surface.id()).then(|| surface.clone())
    }
}
delegate_viewporter!(State);
delegate_fractional_scale!(State);
delegate_presentation!(State);
delegate_single_pixel_buffer!(State);
delegate_content_type!(State);
delegate_keyboard_shortcuts_inhibit!(State);
delegate_pointer_gestures!(State);
delegate_xwayland_keyboard_grab!(State);
delegate_drm_syncobj!(State);
