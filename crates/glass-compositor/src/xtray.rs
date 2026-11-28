//! The old X11 tray (the freedesktop "System Tray Protocol" over XEmbed), used by Wine and Proton programs and older
//! X11 applications. This takes the tray selection on Glass's own Xwayland display, keeps each docked icon in a hidden
//! window, copies its picture to the shell's tray, and passes clicks back to it.
use glass_shell::tray::{Click, External, Icon, Item, Msg, Status};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, ImageFormat, PropMode, SetMode, StackMode, VisualClass, Window, WindowClass};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The class of the hidden windows (the compositor does not show windows of this class).
pub const CLASS: &str = "glass-xembed";
const SIZE: u16 = 32;
const MAX_ICONS: usize = 24;
const REQUEST_DOCK: u32 = 0;
const EMBEDDED_NOTIFY: u32 = 0;
/// Where the hidden windows wait: far outside any screen.
const AWAY: i32 = -4000;

/// A click the compositor is to make on a hidden window: X button numbers (1 left, 2 middle, 3 right, 4-7 wheel) at
/// screen point (x, y), which is `half` pixels in from the window's top-left corner.
#[derive(Debug, Clone, Copy)]
pub struct Press {
    pub window: Window,
    pub button: u8,
    pub x: i32,
    pub y: i32,
    pub half: i32,
}

struct Docked {
    container: Window,
    /// Where it was last clicked.
    last_at: (i32, i32),
    /// When to move it off the screen again.
    away_at: Option<Instant>,
    key: String,
    title: String,
    shown: Option<Arc<tiny_skia::Pixmap>>,
}

struct Atoms {
    opcode: Atom,
    visual: Atom,
    orientation: Atom,
    manager: Atom,
    xembed: Atom,
    wm_name: Atom,
    utf8: Atom,
}

struct Host {
    conn: RustConnection,
    root: Window,
    visual: u32,
    depth: u8,
    colormap: u32,
    atoms: Atoms,
    icons: HashMap<Window, Docked>,
    tray: External,
    presses: Sender<Press>,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn atom(conn: &RustConnection, name: &str) -> Result<Atom> {
    Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
}

/// Pixels of a 32-bit `ZPixmap` (blue, green, red, alpha-or-unused) as a premultiplied picture. None when nothing has
/// been painted yet.
pub fn picture(data: &[u8], w: u32, h: u32, has_alpha: bool) -> Option<tiny_skia::Pixmap> {
    if data.len() < (w * h * 4) as usize {
        return None;
    }
    let mut pm = tiny_skia::Pixmap::new(w, h)?;
    let mut painted = false;
    for (d, s) in pm.data_mut().chunks_exact_mut(4).zip(data.chunks_exact(4)) {
        let a = if has_alpha { s[3] } else { 255 };
        painted |= if has_alpha { a != 0 } else { s[0] != 0 || s[1] != 0 || s[2] != 0 };
        d[0] = s[2].min(a);
        d[1] = s[1].min(a);
        d[2] = s[0].min(a);
        d[3] = a;
    }
    painted.then_some(pm)
}

impl Host {
    fn new(display: u32, tray: External, presses: Sender<Press>) -> Result<Host> {
        let (conn, screen) = RustConnection::connect(Some(&format!(":{display}")))?;
        let s = &conn.setup().roots[screen];
        let root = s.root;
        // icons with see-through parts need a 32-bit visual
        let argb = s.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| d.visuals.iter()).find(|v| v.class == VisualClass::TRUE_COLOR).map(|v| v.visual_id);
        let (visual, depth) = argb.map(|v| (v, 32)).unwrap_or((s.root_visual, s.root_depth));
        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, root, visual)?;
        let atoms = Atoms { opcode: atom(&conn, "_NET_SYSTEM_TRAY_OPCODE")?, visual: atom(&conn, "_NET_SYSTEM_TRAY_VISUAL")?, orientation: atom(&conn, "_NET_SYSTEM_TRAY_ORIENTATION")?, manager: atom(&conn, "MANAGER")?, xembed: atom(&conn, "_XEMBED")?, wm_name: atom(&conn, "_NET_WM_NAME")?, utf8: atom(&conn, "UTF8_STRING")? };
        let selection = atom(&conn, &format!("_NET_SYSTEM_TRAY_S{screen}"))?;
        if conn.get_selection_owner(selection)?.reply()?.owner != x11rb::NONE {
            return Err("another X11 tray is already running".into());
        }
        let owner = conn.generate_id()?;
        conn.create_window(0, owner, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
        conn.change_property32(PropMode::REPLACE, owner, atoms.visual, AtomEnum::VISUALID, &[visual])?;
        conn.change_property32(PropMode::REPLACE, owner, atoms.orientation, AtomEnum::CARDINAL, &[0])?;
        conn.set_selection_owner(owner, selection, x11rb::CURRENT_TIME)?;
        if conn.get_selection_owner(selection)?.reply()?.owner != owner {
            return Err("could not become the X11 tray".into());
        }
        // tell waiting programs that there is a tray now
        let announce = ClientMessageEvent::new(32, root, atoms.manager, [x11rb::CURRENT_TIME, selection, owner, 0, 0]);
        conn.send_event(false, root, EventMask::STRUCTURE_NOTIFY, announce)?;
        conn.flush()?;
        Ok(Host { conn, root, visual, depth, colormap, atoms, icons: HashMap::new(), tray, presses })
    }

    fn text(&self, w: Window, property: Atom, kind: Atom) -> Option<String> {
        let r = self.conn.get_property(false, w, property, kind, 0, 256).ok()?.reply().ok()?;
        let s: String = String::from_utf8_lossy(&r.value).split('\0').next().unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect();
        (!s.is_empty()).then_some(s)
    }
    fn title(&self, w: Window) -> String {
        self.text(w, self.atoms.wm_name, self.atoms.utf8)
            .or_else(|| self.text(w, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()))
            .or_else(|| self.text(w, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into()))
            .unwrap_or_else(|| "Application".into())
    }

    fn dock(&mut self, icon: Window) -> Result<()> {
        if self.icons.contains_key(&icon) || self.icons.len() >= MAX_ICONS || icon == self.root {
            return Ok(());
        }
        // it must exist
        self.conn.get_window_attributes(icon)?.reply()?;
        let container = self.conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1).background_pixel(0).border_pixel(0).colormap(self.colormap).event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        self.conn.create_window(self.depth, container, self.root, AWAY as i16, AWAY as i16, SIZE, SIZE, 0, WindowClass::INPUT_OUTPUT, self.visual, &aux)?;
        self.conn.change_property8(PropMode::REPLACE, container, AtomEnum::WM_CLASS, AtomEnum::STRING, format!("{CLASS}\0{CLASS}\0").as_bytes())?;
        self.conn.change_window_attributes(icon, &x11rb::protocol::xproto::ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY))?;
        // if Nacre ends, the icon goes back to the root window instead of being destroyed
        self.conn.change_save_set(SetMode::INSERT, icon)?;
        self.conn.map_window(container)?;
        self.conn.reparent_window(icon, container, 0, 0)?;
        self.conn.configure_window(icon, &ConfigureWindowAux::new().x(0).y(0).width(SIZE as u32).height(SIZE as u32))?;
        let hello = ClientMessageEvent::new(32, icon, self.atoms.xembed, [x11rb::CURRENT_TIME, EMBEDDED_NOTIFY, 0, container, 0]);
        self.conn.send_event(false, icon, EventMask::NO_EVENT, hello)?;
        self.conn.map_window(icon)?;
        self.conn.flush()?;
        let title = self.title(icon);
        let key = format!("x11:{icon}");
        self.tray.put(Item { key: key.clone(), id: title.clone(), title: title.clone(), status: Status::Active, ..Default::default() });
        self.icons.insert(icon, Docked { container, key, title, shown: None, last_at: (SIZE as i32, SIZE as i32), away_at: None });
        Ok(())
    }

    fn undock(&mut self, icon: Window) {
        if let Some(d) = self.icons.remove(&icon) {
            self.tray.remove(&d.key);
            let _ = self.conn.destroy_window(d.container);
            let _ = self.conn.flush();
        }
    }

    /// Copy each icon's picture when it changed.
    fn refresh(&mut self) {
        let mut gone = vec![];
        for (&w, d) in self.icons.iter_mut() {
            let reply = self.conn.get_image(ImageFormat::Z_PIXMAP, w, 0, 0, SIZE, SIZE, !0).ok().map(|c| c.reply());
            let image = match reply {
                Some(Ok(i)) => i,
                Some(Err(x11rb::errors::ReplyError::X11Error(e))) if e.error_kind == x11rb::protocol::ErrorKind::Window || e.error_kind == x11rb::protocol::ErrorKind::Drawable => {
                    gone.push(w);
                    continue;
                }
                _ => continue,
            };
            let Some(pm) = picture(&image.data, SIZE as u32, SIZE as u32, image.depth == 32) else { continue };
            if d.shown.as_ref().is_some_and(|old| old.data() == pm.data()) {
                continue;
            }
            let pm = Arc::new(pm);
            d.shown = Some(pm.clone());
            self.tray.put(Item { key: d.key.clone(), id: d.title.clone(), title: d.title.clone(), status: Status::Active, icon: Some(Icon { pm, symbolic: false }), ..Default::default() });
        }
        for w in gone {
            self.undock(w);
        }
    }

    /// Click the icon at screen point (x, y). The hidden window is put under that point (so that menus open there) and
    /// the compositor presses the button on it through the real input path: programs get the same events as from a mouse.
    fn press(&mut self, icon: Window, button: u8, at: Option<(i32, i32)>) -> Result<()> {
        let Some(d) = self.icons.get_mut(&icon) else { return Ok(()) };
        // a wheel turn has no position of its own
        let (x, y) = at.unwrap_or(d.last_at);
        d.last_at = (x, y);
        let half = SIZE as i32 / 2;
        self.conn.configure_window(d.container, &ConfigureWindowAux::new().x(x - half).y(y - half).stack_mode(StackMode::ABOVE))?;
        self.conn.sync()?;
        d.away_at = Some(Instant::now() + Duration::from_millis(2500));
        let _ = self.presses.send(Press { window: d.container, button, x, y, half });
        Ok(())
    }
    /// Move the clicked windows out of the way again.
    fn put_away(&mut self) -> Result<()> {
        for d in self.icons.values_mut() {
            if d.away_at.is_some_and(|t| t <= Instant::now()) {
                d.away_at = None;
                self.conn.configure_window(d.container, &ConfigureWindowAux::new().x(AWAY).y(AWAY))?;
                self.conn.flush()?;
            }
        }
        Ok(())
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::ClientMessage(m) if m.type_ == self.atoms.opcode => {
                let data = m.data.as_data32();
                if data[1] == REQUEST_DOCK {
                    if let Err(e) = self.dock(data[2]) {
                        eprintln!("x11 tray: could not dock an icon: {e}");
                    }
                }
            }
            Event::DestroyNotify(d) => self.undock(d.window),
            Event::ReparentNotify(r) => {
                // the program took its icon back
                if self.icons.get(&r.window).is_some_and(|d| d.container != r.parent) {
                    self.undock(r.window);
                }
            }
            Event::PropertyNotify(p) if self.icons.contains_key(&p.window) && (p.atom == self.atoms.wm_name || p.atom == u32::from(AtomEnum::WM_NAME)) => {
                let title = self.title(p.window);
                if let Some(d) = self.icons.get_mut(&p.window) {
                    d.title = title;
                    d.shown = None;
                }
            }
            _ => {}
        }
    }

    fn run(mut self) -> Result<()> {
        let mut last = Instant::now();
        loop {
            while let Some(e) = self.conn.poll_for_event()? {
                self.event(e);
            }
            for m in self.tray.requests() {
                let (key, button, at) = match m {
                    Msg::Click { key, click, x, y } => (key, match click {
                        Click::Primary => 1,
                        Click::Middle => 2,
                        Click::Context => 3,
                    }, Some((x, y))),
                    // wheel notches are buttons 4 (up) and 5 (down)
                    Msg::Scroll { key, delta, horizontal } => {
                        let button = match (horizontal, delta > 0) {
                            (false, true) => 4,
                            (false, false) => 5,
                            (true, true) => 6,
                            (true, false) => 7,
                        };
                        (key, button, None)
                    }
                    _ => continue,
                };
                if let Some(w) = key.strip_prefix("x11:").and_then(|k| k.parse().ok()) {
                    self.press(w, button, at)?;
                }
            }
            self.put_away()?;
            if last.elapsed() >= Duration::from_millis(400) {
                last = Instant::now();
                self.refresh();
                self.conn.flush()?;
            }
            if self.tray.closed() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(if self.icons.is_empty() { 120 } else { 30 }));
        }
    }
}

/// Be the X11 tray of display `:display`, until it (or the shell's tray) goes away.
pub fn start(display: u32, tray: External, presses: Sender<Press>) {
    let r = std::thread::Builder::new().name("x11-tray".into()).spawn(move || {
        // the display may still be starting
        let mut wait = Duration::from_millis(100);
        let mut tray = Some(tray);
        for _ in 0..8 {
            if RustConnection::connect(Some(&format!(":{display}"))).is_ok() {
                break;
            }
            std::thread::sleep(wait);
            wait *= 2;
        }
        match Host::new(display, tray.take().expect("once"), presses).and_then(|h| h.run()) {
            // Xwayland ending closes the connection: that is the normal end
            Ok(()) => {}
            Err(e) => eprintln!("x11 tray: {e}"),
        }
    });
    if let Err(e) = r {
        eprintln!("x11 tray: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn x_pixels_become_pictures() {
        // blue, green, red, alpha
        let pm = picture(&[30, 20, 10, 255, 200, 100, 50, 128], 2, 1, true).unwrap();
        assert_eq!(pm.data(), [10, 20, 30, 255, 50, 100, 128, 128]);
        assert_eq!(picture(&[1, 2, 3, 0], 1, 1, false).unwrap().data(), [3, 2, 1, 255]);
        assert!(picture(&[0, 0, 0, 0], 1, 1, true).is_none() && picture(&[0, 0, 0, 9], 1, 1, false).is_none());
        assert!(picture(&[0; 3], 1, 1, true).is_none());
    }
}
