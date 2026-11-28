//! The session clipboard. Whatever an application copies is read in all its forms (text, pictures, rich text, an app's
//! own formats) and the last ten are kept, in memory only. When the application that copied goes away, the desktop
//! offers what it had; X11 and Wayland applications paste from each other.
use super::*;
use glass_shell::desktop::clip_ui::{ClipItem, Parts};
use smithay::wayland::selection::data_device::{clear_data_device_selection, current_data_device_selection_userdata};
use smithay::wayland::selection::primary_selection::{clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection, set_primary_selection};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// How many copies are remembered.
pub const KEEP: usize = 10;
/// Limits: one form of a copy, a whole copy, and everything remembered.
const MOST_PART: usize = 24 << 20;
const MOST_COPY: usize = 48 << 20;
const MOST_ALL: usize = 160 << 20;
const MOST_FORMS: usize = 32;
/// How long an application has to hand over what it copied.
const WAIT: Duration = Duration::from_secs(4);
/// Password managers mark what must not be remembered.
const SECRET: &str = "x-kde-passwordManagerHint";
const PROBE: &str = "application/x-nacre-probe";
/// Counts applications that went away.
pub(super) static DISCONNECTS: AtomicU64 = AtomicU64::new(0);

/// What the desktop itself holds as a selection.
#[derive(Clone, Debug)]
pub enum Held {
    /// Copied data the desktop hands out.
    Data(Arc<Parts>),
    /// An X11 application's: asked of it when somebody pastes.
    X11,
}

#[derive(Default)]
pub struct Clips {
    /// A new copy waiting to be read: its forms, and whether an X11 application made it.
    pending: Option<(Vec<String>, bool)>,
    reading: Option<Reading>,
    /// The copy now on the clipboard, once read.
    current: Option<Arc<Parts>>,
    /// The desktop is the one offering it.
    serving: bool,
    /// An X11 application still owns it on the X11 side.
    from_x: bool,
    probed: Option<Instant>,
    /// Disconnections seen, and a question out to the owner of the clipboard: does it still answer?
    disconnects: u64,
    asking: Option<Receiver<bool>>,
    history: Vec<(u64, Arc<Parts>, ClipItem)>,
    next: u64,
}
struct Reading {
    wanted: Vec<String>,
    got: Vec<(String, Arc<Vec<u8>>)>,
    answered: usize,
    rx: Receiver<(String, Option<Vec<u8>>)>,
    since: Instant,
}

/// Requests of the selection machinery itself, not forms of the copied thing.
fn wanted(forms: &[String]) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for f in forms {
        if !["SAVE_TARGETS", "TARGETS", "MULTIPLE", "TIMESTAMP", "DELETE"].contains(&f.as_str()) && f.len() < 256 && !v.contains(f) && v.len() < MOST_FORMS {
            v.push(f.clone());
        }
    }
    v
}
/// The data for a form, taking the usual names of plain text as the same thing.
pub fn part<'a>(parts: &'a Parts, form: &str) -> Option<&'a Arc<Vec<u8>>> {
    parts.iter().find(|p| p.0 == form).or_else(|| TEXT_MIMES.contains(&form).then(|| parts.iter().find(|p| TEXT_MIMES.contains(&p.0.as_str()))).flatten()).map(|p| &p.1)
}
fn forms(parts: &Parts) -> Vec<String> {
    parts.iter().map(|p| p.0.clone()).collect()
}
pub fn text_parts(text: &str) -> Parts {
    let bytes = Arc::new(text.as_bytes().to_vec());
    TEXT_MIMES.iter().map(|m| (m.to_string(), bytes.clone())).collect()
}
/// Write on a thread: a reader that is slow (or never reads) must not stall the desktop.
fn hand_over(fd: std::os::fd::OwnedFd, data: Arc<Vec<u8>>) {
    std::thread::spawn(move || {
        let _ = std::fs::File::from(fd).write_all(&data);
    });
}

/// Ask the X11 owner of the clipboard for each form in turn (large ones arrive in pieces, "INCR").
fn x_read(display: u32, wanted: &[String], tx: &std::sync::mpsc::Sender<(String, Option<Vec<u8>>)>) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, EventMask, Property, WindowClass};
    use x11rb::protocol::Event;
    let (conn, screen) = x11rb::connect(Some(&format!(":{display}")))?;
    let root = &conn.setup().roots[screen];
    let window = conn.generate_id()?;
    conn.create_window(0, window, root.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE))?;
    let atom = |name: &str| -> Result<u32, Box<dyn std::error::Error>> { Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom) };
    let (clipboard, into, incr) = (atom("CLIPBOARD")?, atom("NACRE_CLIPBOARD")?, atom("INCR")?);
    let until = Instant::now() + WAIT;
    let next = || -> Result<Option<Event>, Box<dyn std::error::Error>> {
        while Instant::now() < until {
            if let Some(e) = conn.poll_for_event()? {
                return Ok(Some(e));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(None)
    };
    for form in wanted {
        // the window manager's names for plain text
        let target = atom(match form.as_str() {
            "text/plain;charset=utf-8" => "UTF8_STRING",
            "text/plain" => "TEXT",
            other => other,
        })?;
        conn.delete_property(window, into)?;
        conn.convert_selection(window, clipboard, target, into, x11rb::CURRENT_TIME)?;
        conn.flush()?;
        let mut answer = None;
        while let Some(e) = next()? {
            if let Event::SelectionNotify(n) = e {
                if n.requestor == window && n.target == target {
                    answer = Some(n.property);
                    break;
                }
            }
        }
        let mut data = None;
        if answer == Some(into) {
            let first = conn.get_property(true, window, into, 0u32, 0, (MOST_PART / 4) as u32 + 1)?.reply()?;
            if first.type_ == incr {
                // each deletion of the property asks for the next piece; an empty one ends it
                conn.flush()?;
                let mut all = vec![];
                while let Some(e) = next()? {
                    if matches!(e, Event::PropertyNotify(p) if p.window == window && p.atom == into && p.state == Property::NEW_VALUE) {
                        let piece = conn.get_property(true, window, into, 0u32, 0, (MOST_PART / 4) as u32 + 1)?.reply()?;
                        conn.flush()?;
                        if piece.value.is_empty() {
                            data = (all.len() <= MOST_PART).then_some(all);
                            break;
                        }
                        if all.len() <= MOST_PART {
                            all.extend(piece.value);
                        }
                    }
                }
            } else if first.bytes_after == 0 && first.value.len() <= MOST_PART {
                data = Some(first.value);
            }
        }
        if tx.send((form.clone(), data)).is_err() {
            break;
        }
    }
    conn.destroy_window(window)?;
    conn.flush()?;
    Ok(())
}

impl State {
    /// Tell X11 applications what is offered now.
    pub(super) fn x_offers(&mut self, target: SelectionTarget, forms: Option<Vec<String>>) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.new_selection(target, forms) {
                self.log.push(format!("X11 selection: {e}"));
            }
        }
    }
    /// A Wayland application copied (or cleared).
    pub(super) fn client_selection(&mut self, target: SelectionTarget, offered: Option<Vec<String>>) {
        self.x_offers(target, offered.clone());
        if target == SelectionTarget::Clipboard {
            self.clips.current = None;
            self.clips.serving = false;
            self.clips.from_x = false;
            self.clips.reading = None;
            self.clips.pending = offered.map(|f| (f, false));
        }
    }
    /// Someone pastes something the desktop holds.
    pub(super) fn serve(&mut self, target: SelectionTarget, form: String, fd: std::os::fd::OwnedFd, held: &Held) {
        match held {
            Held::Data(parts) => {
                if let Some(data) = part(parts, &form) {
                    hand_over(fd, data.clone());
                }
            }
            Held::X11 => {
                let handle = self.loop_handle.clone();
                if let Some(xwm) = self.xwm.as_mut() {
                    if let Err(e) = xwm.send_selection(target, form, fd, handle) {
                        self.log.push(format!("X11 paste: {e}"));
                    }
                }
            }
        }
    }
    /// An X11 application pastes.
    pub(super) fn x_paste(&mut self, target: SelectionTarget, form: String, fd: std::os::fd::OwnedFd) {
        let held = match target {
            SelectionTarget::Clipboard => current_data_device_selection_userdata(&self.seat).map(|h| h.clone()),
            SelectionTarget::Primary => current_primary_selection_userdata(&self.seat).map(|h| h.clone()),
        };
        match held {
            Some(Held::Data(parts)) => {
                if let Some(data) = part(&parts, &form) {
                    hand_over(fd, data.clone());
                }
            }
            // X11 to X11 goes directly, never through here
            Some(Held::X11) => {}
            None => {
                let result = match target {
                    SelectionTarget::Clipboard => request_data_device_client_selection::<State>(&self.seat, form, fd).map_err(|e| e.to_string()),
                    SelectionTarget::Primary => request_primary_client_selection::<State>(&self.seat, form, fd).map_err(|e| e.to_string()),
                };
                if let Err(e) = result {
                    self.log.push(format!("X11 paste: {e}"));
                }
            }
        }
    }
    /// An X11 application copied.
    pub(super) fn x_copied(&mut self, target: SelectionTarget, offered: Vec<String>) {
        let (dh, seat) = (self.dh.clone(), self.seat.clone());
        match target {
            SelectionTarget::Clipboard => {
                set_data_device_selection::<State>(&dh, &seat, offered.clone(), Held::X11);
                self.clips.current = None;
                self.clips.serving = false;
                self.clips.from_x = true;
                self.clips.reading = None;
                self.clips.pending = Some((offered, true));
            }
            SelectionTarget::Primary => set_primary_selection::<State>(&dh, &seat, offered, Held::X11),
        }
    }
    /// The X11 owner is gone or let go.
    pub(super) fn x_cleared(&mut self, target: SelectionTarget) {
        let (dh, seat) = (self.dh.clone(), self.seat.clone());
        match target {
            SelectionTarget::Clipboard => {
                if std::mem::take(&mut self.clips.from_x) {
                    // what it had stays pasteable
                    match self.clips.current.clone() {
                        Some(parts) => self.offer(parts),
                        None => clear_data_device_selection::<State>(&dh, &seat),
                    }
                }
            }
            SelectionTarget::Primary => {
                if matches!(current_primary_selection_userdata(&seat).as_deref(), Some(Held::X11)) {
                    clear_primary_selection::<State>(&dh, &seat);
                }
            }
        }
    }
    /// The desktop offers `parts` as the clipboard.
    pub(super) fn offer(&mut self, parts: Arc<Parts>) {
        let (dh, seat) = (self.dh.clone(), self.seat.clone());
        set_data_device_selection::<State>(&dh, &seat, forms(&parts), Held::Data(parts.clone()));
        self.x_offers(SelectionTarget::Clipboard, Some(forms(&parts)));
        self.clips.current = Some(parts);
        self.clips.serving = true;
        self.clips.from_x = false;
        self.clips.pending = None;
        self.clips.reading = None;
    }
}

impl Compositor {
    /// Read new copies, keep them pasteable, and remember them. True when the history changed.
    pub(super) fn pump_clipboard(&mut self) -> bool {
        if let Some((offered, x11)) = self.state.clips.pending.take() {
            let wanted = wanted(&offered);
            // what a password manager copies is left with it alone
            if !wanted.iter().any(|f| f == SECRET) {
                let (tx, rx) = channel();
                let mut asked = vec![];
                if x11 {
                    // read from X11 here (the window manager's own transfer only handles text)
                    if let Some(display) = self.state.xdisplay {
                        asked = wanted.clone();
                        std::thread::spawn(move || {
                            if let Err(e) = x_read(display, &wanted, &tx) {
                                eprintln!("clipboard: reading from X11: {e}");
                            }
                        });
                    }
                } else {
                    for form in wanted {
                        let Ok((reader, writer)) = std::io::pipe() else { break };
                        if request_data_device_client_selection::<State>(&self.state.seat, form.clone(), std::os::fd::OwnedFd::from(writer)).is_ok() {
                            asked.push(form.clone());
                            let tx = tx.clone();
                            std::thread::spawn(move || {
                                let mut bytes = vec![];
                                let ok = reader.take(MOST_PART as u64 + 1).read_to_end(&mut bytes).is_ok() && bytes.len() <= MOST_PART;
                                let _ = tx.send((form, ok.then_some(bytes)));
                            });
                        }
                    }
                }
                self.state.clips.reading = Some(Reading { wanted: asked, got: vec![], answered: 0, rx, since: Instant::now() });
            }
        }
        let mut finished = false;
        if let Some(r) = self.state.clips.reading.as_mut() {
            while let Ok((form, bytes)) = r.rx.try_recv() {
                r.answered += 1;
                let held: usize = r.got.iter().map(|g| g.1.len()).sum();
                if let Some(b) = bytes.filter(|b| !b.is_empty() && held + b.len() <= MOST_COPY) {
                    r.got.push((form, Arc::new(b)));
                }
            }
            finished = r.answered >= r.wanted.len() || r.since.elapsed() > WAIT;
        }
        let mut changed = false;
        if finished {
            let r = self.state.clips.reading.take().expect("checked");
            // in the order the application offered them
            let mut got = r.got;
            got.sort_by_key(|g| r.wanted.iter().position(|w| *w == g.0));
            if !got.is_empty() {
                let parts = Arc::new(got);
                self.state.clips.current = Some(parts.clone());
                if self.state.clips.from_x {
                    // Wayland applications are given every form from the copy just read; X11 keeps its owner
                    let (dh, seat) = (self.state.dh.clone(), self.state.seat.clone());
                    set_data_device_selection::<State>(&dh, &seat, forms(&parts), Held::Data(parts.clone()));
                }
                self.remember(parts);
                changed = true;
            }
        }
        // the application that copied is gone: its copy is offered by the desktop
        self.ask_whether_the_owner_remains();
        let c = &self.state.clips;
        if !c.serving && c.current.is_some() && c.probed.is_none_or(|t| t.elapsed() > Duration::from_millis(200)) {
            self.state.clips.probed = Some(Instant::now());
            if let Ok(null) = std::fs::File::options().write(true).open("/dev/null") {
                if matches!(request_data_device_client_selection::<State>(&self.state.seat, PROBE.into(), null.into()), Err(SelectionRequestError::NoSelection)) {
                    if let Some(parts) = self.state.clips.current.clone() {
                        self.state.offer(parts);
                    }
                }
            }
        }
        changed
    }
    /// When an application goes away, ask the clipboard's owner for its smallest form: one that is gone says nothing.
    fn ask_whether_the_owner_remains(&mut self) {
        let c = &mut self.state.clips;
        if let Some(answer) = c.asking.as_ref().and_then(|r| r.try_recv().ok()) {
            c.asking = None;
            if !answer && !c.serving {
                if let Some(parts) = c.current.clone() {
                    self.state.offer(parts);
                }
            }
        }
        let c = &mut self.state.clips;
        let now = DISCONNECTS.load(Ordering::Relaxed);
        if now == c.disconnects || c.serving || c.asking.is_some() {
            if c.serving || c.current.is_none() {
                c.disconnects = now;
            }
            return;
        }
        let Some(form) = c.current.as_ref().and_then(|p| p.iter().min_by_key(|x| x.1.len())).map(|x| x.0.clone()) else { return };
        c.disconnects = now;
        let Ok((reader, writer)) = std::io::pipe() else { return };
        if request_data_device_client_selection::<State>(&self.state.seat, form, std::os::fd::OwnedFd::from(writer)).is_ok() {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let mut one = [0u8; 1];
                let _ = tx.send(matches!(reader.take(1).read(&mut one), Ok(1)));
            });
            self.state.clips.asking = Some(rx);
        }
    }
    /// Put a copy at the top of the history.
    pub(super) fn remember(&mut self, parts: Arc<Parts>) {
        let c = &mut self.state.clips;
        c.history.retain(|h| h.1 != parts);
        c.next += 1;
        let item = ClipItem::describe(c.next, &parts);
        c.history.insert(0, (c.next, parts, item));
        c.history.truncate(KEEP);
        let size = |h: &(u64, Arc<Parts>, ClipItem)| h.2.bytes;
        while c.history.len() > 1 && c.history.iter().map(size).sum::<usize>() > MOST_ALL {
            c.history.pop();
        }
        self.publish_clips();
    }
    pub(super) fn publish_clips(&mut self) {
        self.desktop.clips = self.state.clips.history.iter().map(|h| h.2.clone()).collect();
        self.dirty = true;
    }
    /// A copy from the history goes back on the clipboard.
    pub(super) fn use_clip(&mut self, id: u64) {
        let Some(at) = self.state.clips.history.iter().position(|h| h.0 == id) else { return };
        let entry = self.state.clips.history.remove(at);
        let parts = entry.1.clone();
        self.state.clips.history.insert(0, entry);
        self.state.offer(parts);
        self.publish_clips();
    }
    /// Forget one copy, or all of them; one that is on the clipboard leaves it.
    pub(super) fn forget_clips(&mut self, id: Option<u64>) {
        let current = self.state.clips.current.clone();
        let c = &mut self.state.clips;
        let gone: Vec<Arc<Parts>> = c.history.iter().filter(|h| id.is_none_or(|i| h.0 == i)).map(|h| h.1.clone()).collect();
        c.history.retain(|h| id.is_some_and(|i| h.0 != i));
        if current.is_some_and(|now| id.is_none() || gone.contains(&now)) {
            c.current = None;
            c.serving = false;
            let (dh, seat) = (self.state.dh.clone(), self.state.seat.clone());
            clear_data_device_selection::<State>(&dh, &seat);
            self.state.x_offers(SelectionTarget::Clipboard, None);
        }
        self.publish_clips();
    }
}
