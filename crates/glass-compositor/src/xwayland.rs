//! X11 application support through Xwayland: an X window manager that maps X11 windows into the glass shell.
//! Managed windows become ordinary hosted windows; override-redirect windows (menus, tooltips, drop-downs) are
//! shown at their own X coordinates. The shell reports where each X11 window sits (`ShellEvent::Place`) so
//! Xwayland translates pointer coordinates correctly.
use super::*;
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
        self.ingest(root);
        let Some(x) = self.x_by_win(win_id) else { return };
        let (id, or, loc) = (x.id, x.or, x.win.geometry().loc);
        if self.gpu_drawn(root) {
            let Some(p) = self.pix.get(&root.id()) else { return };
            let (w, h) = (p.w / p.scale.max(1) as u32, p.h / p.scale.max(1) as u32);
            let key = self.key_for(root, (0, 0), (w as i32, h as i32));
            if or {
                self.events.push(ClientEvent::OrGpuWindow { id, x: loc.x, y: loc.y, key, w, h });
            } else {
                self.events.push(ClientEvent::GpuBuffer { id, key, w, h, scale: 1 });
            }
            return;
        }
        let Some(img) = self.composite(root) else { return };
        if or {
            self.events.push(ClientEvent::OrWindow { id, x: loc.x, y: loc.y, w: img.w, h: img.h, rgba: img.rgba });
        } else {
            self.events.push(ClientEvent::Buffer { id, w: img.w, h: img.h, rgba: img.rgba, scale: 1 });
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
        let id = self.next_id;
        self.next_id += 1;
        self.log.push(format!("x11 override-redirect id={id}"));
        self.x_wins.push(XWin { id, win: window, or: true });
    }
    fn unmapped_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x_gone(&window);
    }
    fn destroyed_window(&mut self, _xwm: XwmId, window: X11Surface) {
        self.x_gone(&window);
    }
    fn configure_request(&mut self, _xwm: XwmId, window: X11Surface, x: Option<i32>, y: Option<i32>, w: Option<u32>, h: Option<u32>, _reorder: Option<Reorder>) {
        // grant what the app asks for; the shell then re-places managed windows
        let g = window.geometry();
        let rect = Rectangle::<i32, Logical>::new((x.unwrap_or(g.loc.x), y.unwrap_or(g.loc.y)).into(), (w.map(|v| v as i32).unwrap_or(g.size.w), h.map(|v| v as i32).unwrap_or(g.size.h)).into());
        let _ = window.configure(rect);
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
    /// The X display apps should use, once Xwayland is enabled.
    pub fn x_display(&self) -> Option<u32> {
        self.state.xdisplay
    }
}
