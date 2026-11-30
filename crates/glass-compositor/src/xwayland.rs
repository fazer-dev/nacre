//! X11 application support through Xwayland: an X window manager that maps X11 windows into the glass shell.
//! Managed windows become ordinary hosted windows; override-redirect windows (menus, tooltips, drop-downs) are
//! shown at their own X coordinates. The shell reports where each X11 window sits (`ShellEvent::Place`) so
//! Xwayland translates pointer coordinates correctly.
use super::*;
use smithay::wayland::selection::SelectionTarget;
use smithay::{
    reexports::x11rb::protocol::xproto::Window as X11Window,
    utils::{Logical, Rectangle},
    wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    xwayland::{
        xwm::{Reorder, ResizeEdge, WmWindowProperty, XwmId},
        X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler,
    },
};

/// One X11 window known to the window manager.
pub struct XWin {
    pub id: u32,
    pub win: X11Surface,
    pub or: bool,
}

impl State {
    pub(super) fn x_by_win(&self, w: X11Window) -> Option<&XWin> {
        self.x_wins.iter().find(|x| x.win.window_id() == w)
    }
    pub(super) fn x_by_id(&self, id: u32) -> Option<&XWin> {
        self.x_wins.iter().find(|x| x.id == id)
    }
    /// Publish the pixels of an X11 window after its wl_surface committed.
    pub(super) fn publish_x(&mut self, root: &WlSurface, win_id: X11Window) {
        // tray icons are read through X; their windows are never drawn
        if self.tray_holders.iter().any(|w| w.window_id() == win_id) {
            return;
        }
        self.ingest(root);
        let Some(x) = self.x_by_win(win_id) else { return };
        let (id, or, loc) = (x.id, x.or, x.win.geometry().loc);
        if self.gpu_drawn(root) {
            let Some(p) = self.pix.get(&root.id()) else { return };
            let (w, h) = (p.logical().0.max(0) as u32, p.logical().1.max(0) as u32);
            let key = self.key_for(root, (0, 0), (w as i32, h as i32));
            if or {
                self.events.push(ClientEvent::OrGpuWindow { id, x: loc.x, y: loc.y, key, w, h });
            } else {
                self.events.push(ClientEvent::GpuBuffer { id, key, w, h, scale: 1.0 });
            }
            return;
        }
        let Some(img) = self.composite(root) else { return };
        if or {
            self.events.push(ClientEvent::OrWindow { id, x: loc.x, y: loc.y, w: img.w, h: img.h, rgba: img.rgba });
        } else {
            self.events.push(ClientEvent::Buffer { id, w: img.w, h: img.h, rgba: img.rgba, scale: 1.0 });
        }
    }
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }
    fn surface_associated(&mut self, _xwm: XwmId, wl_surface: WlSurface, surface: X11Surface) {
        self.x_surface_win.insert(wl_surface.id(), surface.window_id());
        // the association completes during the surface's first commit: show what it already drew
        self.publish_x(&wl_surface, surface.window_id());
    }
}

impl XwmHandler for State {
    // ---- the clipboard and the middle-click selection, both ways
    fn allow_selection_access(&mut self, _xwm: XwmId, _selection: SelectionTarget) -> bool {
        // only while an X11 window has the keyboard, as between Wayland applications
        let focus = self.seat.get_keyboard().and_then(|k| k.current_focus());
        focus.is_some_and(|s| self.x_surface_win.contains_key(&s.id()))
    }
    fn send_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_type: String, fd: std::os::fd::OwnedFd) {
        self.x_paste(selection, mime_type, fd);
    }
    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, mime_types: Vec<String>) {
        self.x_copied(selection, mime_types);
    }
    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        self.x_cleared(selection);
    }
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.xwm.as_mut().expect("xwm")
    }
    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}
    fn map_window_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if self.x_by_win(window.window_id()).is_some() {
            return;
        }
        let _ = window.set_mapped(true);
        let id = self.next_id;
        self.next_id += 1;
        let (title, class) = (window.title(), window.class());
        self.log.push(format!("x11 window id={id} title='{title}' class='{class}'"));
        self.x_wins.push(XWin { id, win: window, or: false });
        self.events.push(ClientEvent::NewWindow { id, title });
        self.events.push(ClientEvent::X11 { id });
        if !class.is_empty() {
            self.events.push(ClientEvent::AppId { id, app_id: class });
        }
    }
    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, window: X11Surface) {
        // the hidden holders of X11 tray icons are never shown; they are remembered for clicking
        if window.class() == crate::xtray::CLASS {
            self.tray_holders.retain(|w| w.window_id() != window.window_id());
            self.tray_holders.push(window);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.log.push(format!("x11 override-redirect id={id}"));
        self.x_wins.push(XWin { id, win: window, or: true });
    }
    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x_gone(&window);
    }
    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.tray_holders.retain(|w| w.window_id() != window.window_id());
        self.x_gone(&window);
    }
    fn configure_request(&mut self, _xwm: XwmId, window: X11Surface, x: Option<i32>, y: Option<i32>, w: Option<u32>, h: Option<u32>, _reorder: Option<Reorder>) {
        // grant the size the app asks for and tell the shell, which sizes its frame to match. Where a managed window
        // sits is the shell's business: only menus and the like place themselves
        let g = window.geometry();
        let managed = self.x_by_win(window.window_id()).filter(|x| !x.or).map(|x| x.id);
        let at: (i32, i32) = match managed {
            Some(_) => (g.loc.x, g.loc.y),
            None => (x.unwrap_or(g.loc.x), y.unwrap_or(g.loc.y)),
        };
        let size: (i32, i32) = (w.map(|v| v as i32).unwrap_or(g.size.w), h.map(|v| v as i32).unwrap_or(g.size.h));
        let _ = window.configure(Rectangle::<i32, Logical>::new(at.into(), size.into()));
        if let Some(id) = managed.filter(|_| w.is_some() || h.is_some()) {
            self.events.push(ClientEvent::XSize { id, w: size.0.max(1) as u32, h: size.1.max(1) as u32 });
        }
    }
    fn configure_notify(&mut self, _xwm: XwmId, window: X11Surface, geometry: Rectangle<i32, Logical>, _above: Option<X11Window>) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            if x.or {
                let id = x.id;
                self.events.push(ClientEvent::OrMove { id, x: geometry.loc.x, y: geometry.loc.y });
            }
        }
    }
    fn property_notify(&mut self, _xwm: XwmId, window: X11Surface, property: WmWindowProperty) {
        let Some(x) = self.x_by_win(window.window_id()) else { return };
        let id = x.id;
        match property {
            WmWindowProperty::Title => self.events.push(ClientEvent::Title { id, title: window.title() }),
            WmWindowProperty::Class => self.events.push(ClientEvent::AppId { id, app_id: window.class() }),
            _ => {}
        }
    }
    fn maximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            self.events.push(ClientEvent::Maximize { id: x.id, on: true });
        }
    }
    fn unmaximize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            self.events.push(ClientEvent::Maximize { id: x.id, on: false });
        }
    }
    fn fullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            let (w, h) = self.out_size;
            let _ = window.set_fullscreen(true);
            let _ = window.configure(Rectangle::<i32, Logical>::new((0, 0).into(), (w, h).into()));
            self.events.push(ClientEvent::Fullscreen { id: x.id, on: true });
        }
    }
    fn unfullscreen_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            let _ = window.set_fullscreen(false);
            self.events.push(ClientEvent::Fullscreen { id: x.id, on: false });
        }
    }
    fn minimize_request(&mut self, _xwm: XwmId, window: X11Surface) {
        if let Some(x) = self.x_by_win(window.window_id()) {
            self.events.push(ClientEvent::Minimize { id: x.id });
        }
    }
    fn resize_request(&mut self, _xwm: XwmId, _window: X11Surface, _button: u32, _edge: ResizeEdge) {}
    fn move_request(&mut self, _xwm: XwmId, _window: X11Surface, _button: u32) {}
    fn disconnected(&mut self, _xwm: XwmId) {
        self.xwm = None;
    }
}

impl State {
    fn x_gone(&mut self, window: &X11Surface) {
        if let Some(pos) = self.x_wins.iter().position(|x| x.win.window_id() == window.window_id()) {
            let x = self.x_wins.remove(pos);
            if let Some(wl) = x.win.wl_surface() {
                self.pix.remove(&wl.id());
                self.x_surface_win.remove(&wl.id());
            }
            if self.kbd_focus == Some(x.id) {
                self.kbd_focus = None;
            }
            self.events.push(if x.or { ClientEvent::OrGone { id: x.id } } else { ClientEvent::Gone { id: x.id } });
        }
    }
}

impl Compositor {
    /// Start Xwayland (if installed) and the X window manager. Returns the X display number apps should use
    /// (`DISPLAY=:N`). Safe to call once; fails softly when Xwayland is missing.
    pub fn enable_xwayland(&mut self) -> Result<u32, String> {
        if let Some(n) = self.state.xdisplay {
            return Ok(n);
        }
        let (xw, client) = XWayland::spawn(&self.state.dh, None, std::iter::empty::<(String, String)>(), true, std::process::Stdio::null(), std::process::Stdio::null(), |_| ()).map_err(|e| format!("cannot start Xwayland: {e}"))?;
        let n = xw.display_number();
        self.state.xdisplay = Some(n);
        let handle = self.event_loop.handle();
        let wm_handle = handle.clone();
        handle
            .insert_source(xw, move |event, _, state: &mut State| match event {
                XWaylandEvent::Ready { x11_socket, display_number } => match X11Wm::start_wm(wm_handle.clone(), x11_socket, client.clone()) {
                    Ok(wm) => {
                        state.xwm = Some(wm);
                        state.log.push(format!("Xwayland ready on :{display_number}, window manager started"));
                    }
                    Err(e) => state.log.push(format!("X window manager failed: {e}")),
                },
                XWaylandEvent::Error => state.log.push("Xwayland exited during startup".into()),
            })
            .map_err(|e| format!("event loop: {e}"))?;
        Ok(n)
    }
    /// Once both Xwayland and the desktop's tray exist: old X11 tray icons join the tray.
    pub(crate) fn start_x11_tray(&mut self) {
        if self.xtray_started || self.state.xwm.is_none() {
            return;
        }
        let (Some(display), Some(tray)) = (self.state.xdisplay, self.desktop.tray.as_ref()) else { return };
        self.xtray_started = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.xtray_presses = Some(rx);
        crate::xtray::start(display, tray.external(), tx);
    }
    /// Clicks on old X11 tray icons, made on their hidden windows through the ordinary pointer. Xwayland handles input a
    /// moment after receiving it, so it goes in steps: the pointer enters the window, a little later the button is
    /// pressed, and later still the pointer is given back to whatever it is really over.
    pub(crate) fn x11_tray_presses(&mut self) {
        use std::time::{Duration, Instant};
        if let Some(r) = self.xtray_presses.as_ref() {
            self.xtray_waiting.extend(r.try_iter().map(|p| (p, Instant::now())));
        }
        let Some(ptr) = self.state.seat.get_pointer() else { return };
        let t = self.state.time_ms();
        match self.xtray_click {
            Some((p, entered, false)) if entered.elapsed() >= Duration::from_millis(60) => {
                match p.button {
                    1..=3 => {
                        let code = [0x110, 0x112, 0x111][p.button as usize - 1];
                        for state in [ButtonState::Pressed, ButtonState::Released] {
                            ptr.button(&mut self.state, &ButtonEvent { button: code, state, serial: SERIAL_COUNTER.next_serial(), time: t });
                            ptr.frame(&mut self.state);
                        }
                    }
                    b => {
                        let axis = if b <= 5 { Axis::Vertical } else { Axis::Horizontal };
                        let step = if b % 2 == 0 { -1 } else { 1 };
                        let frame = AxisFrame::new(t).source(AxisSource::Wheel).value(axis, step as f64 * 15.0).v120(axis, step * 120);
                        ptr.axis(&mut self.state, frame);
                        ptr.frame(&mut self.state);
                    }
                }
                self.xtray_click = Some((p, Instant::now(), true));
                let _ = self.display.flush_clients();
            }
            Some((_, clicked, true)) if clicked.elapsed() >= Duration::from_millis(250) => {
                self.xtray_click = None;
                self.pointer_move(self.last_ptr.0, self.last_ptr.1);
                let _ = self.display.flush_clients();
            }
            Some(_) => {}
            None => {
                let Some(&(p, since)) = self.xtray_waiting.first() else { return };
                // the shell acted on the button going down: the click is made once the real button is up again
                if ptr.is_grabbed() && since.elapsed() < Duration::from_secs(2) {
                    return;
                }
                self.xtray_waiting.remove(0);
                let Some(surface) = self.state.tray_holders.iter().find(|w| w.window_id() == p.window).and_then(|w| w.wl_surface()) else {
                    self.state.log.push("x11 tray: the icon's window has no surface yet".into());
                    return;
                };
                if ptr.is_grabbed() || self.desktop.input_captured() {
                    return;
                }
                let at = (p.x as f64, p.y as f64);
                let corner = ((p.x - p.half) as f64, (p.y - p.half) as f64);
                ptr.motion(&mut self.state, Some((surface, corner.into())), &MotionEvent { location: at.into(), serial: SERIAL_COUNTER.next_serial(), time: t });
                ptr.frame(&mut self.state);
                self.xtray_click = Some((p, Instant::now(), false));
                let _ = self.display.flush_clients();
            }
        }
    }
    /// The X display apps should use, once Xwayland is enabled.
    pub fn x_display(&self) -> Option<u32> {
        self.state.xdisplay
    }
}
