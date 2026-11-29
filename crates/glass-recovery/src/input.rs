//! Keyboards, mice and touchpads straight from the kernel (`/dev/input/event*`): there is no session yet to do it for us.
use crate::app::Key;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use xkbcommon::xkb;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
pub const KEY_ESC: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOUCH: u16 = 0x14a;

fn ioc(dir: u64, nr: u64, size: u64) -> libc::c_ulong {
    ((dir << 30) | (size << 16) | ((b'E' as u64) << 8) | nr) as libc::c_ulong
}
/// The bits of a kernel capability or state map.
fn bits(fd: RawFd, nr: u64, len: usize) -> Vec<u8> {
    let mut b = vec![0u8; len];
    // SAFETY: the buffer is `len` bytes long, which is what the request says
    let r = unsafe { libc::ioctl(fd, ioc(2, nr, len as u64) as _, b.as_mut_ptr()) };
    if r < 0 {
        b.fill(0);
    }
    b
}
pub fn bit(map: &[u8], n: u16) -> bool {
    map.get(n as usize / 8).is_some_and(|b| b & (1 << (n % 8)) != 0)
}
fn range(fd: RawFd, axis: u64) -> (i32, i32) {
    let mut info = [0i32; 6];
    // SAFETY: input_absinfo is six 32-bit integers
    let r = unsafe { libc::ioctl(fd, ioc(2, 0x40 + axis, 24) as _, info.as_mut_ptr()) };
    if r < 0 || info[2] <= info[1] { (0, 1) } else { (info[1], info[2]) }
}

struct Device {
    file: File,
    keyboard: bool,
    touchpad: bool,
    abs: [(i32, i32); 2],
    touching: Option<(Instant, f32)>,
    last: [Option<i32>; 2],
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Key(Key, String),
    /// Moved by so many screen pixels.
    Move(f32, f32),
    /// Put at this fraction of the screen (tablets, touch screens).
    Place(Option<f32>, Option<f32>),
    Click,
}

pub struct Input {
    devices: BTreeMap<PathBuf, Device>,
    state: Option<xkb::State>,
    shift: bool,
    scanned: Instant,
    /// Keep the keys from also reaching the text console underneath.
    grab: bool,
}

/// The navigation a key means, whatever the layout.
pub fn nav(code: u16, shift: bool) -> Key {
    match code {
        1 => Key::Escape,
        14 => Key::Backspace,
        15 if shift => Key::BackTab,
        15 => Key::Tab,
        28 | 96 => Key::Enter,
        103 => Key::Up,
        108 => Key::Down,
        105 => Key::Left,
        106 => Key::Right,
        102 => Key::Home,
        107 => Key::End,
        111 => Key::Delete,
        _ => Key::Other,
    }
}
/// The layout and variant from `/etc/vconsole.conf`.
pub fn layout_of(vconsole: &str) -> (String, String) {
    let get = |k: &str| vconsole.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string()).unwrap_or_default();
    let l = get("XKBLAYOUT");
    (if l.is_empty() { "us".into() } else { l }, get("XKBVARIANT"))
}

impl Input {
    pub fn new(vconsole: &str) -> Input {
        let (layout, variant) = layout_of(vconsole);
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(&ctx, "", "", &layout, &variant, None, xkb::KEYMAP_COMPILE_NO_FLAGS).or_else(|| xkb::Keymap::new_from_names(&ctx, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS));
        let mut i = Input { devices: BTreeMap::new(), state: map.map(|m| xkb::State::new(&m)), shift: false, scanned: Instant::now(), grab: true };
        i.scan();
        i
    }
    /// Pick up devices that have appeared (and drop ones that left).
    pub fn scan(&mut self) {
        self.scanned = Instant::now();
        let Ok(dir) = std::fs::read_dir("/dev/input") else { return };
        let found: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))).collect();
        self.devices.retain(|p, _| found.contains(p));
        for p in found {
            if self.devices.contains_key(&p) {
                continue;
            }
            let Ok(file) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&p) else { continue };
            let fd = file.as_raw_fd();
            let keys = bits(fd, 0x20 + EV_KEY as u64, 96);
            let d = Device { keyboard: bit(&keys, KEY_ESC) || bit(&keys, 28), touchpad: bit(&keys, BTN_TOOL_FINGER), abs: [range(fd, 0), range(fd, 1)], touching: None, last: [None, None], file };
            if self.grab {
                grab(&d.file, true);
            }
            self.devices.insert(p, d);
        }
    }
    /// How many input devices there are.
    pub fn count(&self) -> usize {
        self.devices.len()
    }
    pub fn has_keyboard(&self) -> bool {
        self.devices.values().any(|d| d.keyboard)
    }
    /// Give the devices back (while a terminal runs), or take them again.
    pub fn set_grab(&mut self, on: bool) {
        self.grab = on;
        for d in self.devices.values_mut() {
            grab(&d.file, on);
            // what happened meanwhile is not for us
            let mut b = [0u8; 24 * 64];
            while matches!(d.file.read(&mut b), Ok(n) if n > 0) {}
        }
        self.shift = false;
    }
    /// Is `code` held down on any keyboard right now?
    fn down(&self, code: u16) -> bool {
        self.devices.values().any(|d| bit(&bits(d.file.as_raw_fd(), 0x18, 96), code))
    }
    /// Is Esc being held? Looks at the keys' state and listens briefly (a held key repeats).
    pub fn escape_held(&mut self, listen: Duration) -> bool {
        let end = Instant::now() + listen;
        loop {
            if self.down(KEY_ESC) {
                return true;
            }
            for e in self.read(20) {
                if matches!(e, Event::Key(Key::Escape, _)) {
                    return true;
                }
            }
            if Instant::now() >= end {
                return false;
            }
        }
    }
    /// Wait up to `ms` for something to happen.
    pub fn read(&mut self, ms: i32) -> Vec<Event> {
        if self.scanned.elapsed() > Duration::from_millis(500) {
            self.scan();
        }
        let mut fds: Vec<libc::pollfd> = self.devices.values().map(|d| libc::pollfd { fd: d.file.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        // SAFETY: the array holds exactly `len` descriptors that stay open during the call
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
        let mut out = vec![];
        let mut gone = vec![];
        for (path, d) in self.devices.iter_mut() {
            let mut buf = [0u8; 24 * 64];
            loop {
                match d.file.read(&mut buf) {
                    Ok(n) if n >= 24 => {
                        for ev in buf[..n].chunks_exact(24) {
                            let kind = u16::from_ne_bytes([ev[16], ev[17]]);
                            let code = u16::from_ne_bytes([ev[18], ev[19]]);
                            let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
                            translate(d, &mut self.state, &mut self.shift, kind, code, value, &mut out);
                        }
                    }
                    Ok(_) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        gone.push(path.clone());
                        break;
                    }
                }
            }
        }
        for p in gone {
            self.devices.remove(&p);
        }
        out
    }
}
fn grab(f: &File, on: bool) {
    // SAFETY: EVIOCGRAB takes an integer by value
    unsafe { libc::ioctl(f.as_raw_fd(), ioc(1, 0x90, 4) as _, libc::c_int::from(on)) };
}
fn translate(d: &mut Device, state: &mut Option<xkb::State>, shift: &mut bool, kind: u16, code: u16, value: i32, out: &mut Vec<Event>) {
    match kind {
        EV_KEY if code == BTN_LEFT => {
            if value == 1 {
                out.push(Event::Click);
            }
        }
        EV_KEY if code == BTN_TOUCH => {
            if value == 1 {
                d.touching = Some((Instant::now(), 0.0));
                d.last = [None, None];
            } else if let Some((at, moved)) = d.touching.take() {
                // a short touch that stayed put is a tap; a touch screen's is always one
                if !d.touchpad || (at.elapsed() < Duration::from_millis(220) && moved < 12.0) {
                    out.push(Event::Click);
                }
            }
        }
        EV_KEY if code < 0x100 => {
            if code == 42 || code == 54 {
                *shift = value != 0;
            }
            let xcode = xkb::Keycode::new(code as u32 + 8);
            let text = if value != 0 { state.as_ref().map(|s| s.key_get_utf8(xcode)).unwrap_or_default() } else { String::new() };
            // autorepeat does not change what is held
            if value != 2 {
                if let Some(s) = state.as_mut() {
                    s.update_key(xcode, if value == 1 { xkb::KeyDirection::Down } else { xkb::KeyDirection::Up });
                }
            }
            if value != 0 {
                out.push(Event::Key(nav(code, *shift), text.chars().filter(|c| !c.is_control()).collect()));
            }
        }
        EV_REL if code <= 1 => {
            let (dx, dy) = if code == 0 { (value as f32, 0.0) } else { (0.0, value as f32) };
            out.push(Event::Move(dx, dy));
        }
        EV_ABS if code <= 1 => {
            let axis = code as usize;
            let (lo, hi) = d.abs[axis];
            if d.touchpad {
                if let (Some((_, moved)), Some(before)) = (d.touching.as_mut(), d.last[axis]) {
                    // the pad's width is about a screen and a half of travel
                    let step = (value - before) as f32 / (d.abs[0].1 - d.abs[0].0).max(1) as f32 * 1400.0;
                    *moved += step.abs();
                    out.push(if axis == 0 { Event::Move(step, 0.0) } else { Event::Move(0.0, step) });
                }
                d.last[axis] = Some(value);
            } else {
                let f = ((value - lo) as f32 / (hi - lo) as f32).clamp(0.0, 1.0);
                out.push(if axis == 0 { Event::Place(Some(f), None) } else { Event::Place(None, Some(f)) });
            }
        }
        EV_SYN => {}
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_navigate_and_type_in_the_chosen_layout() {
        assert_eq!((nav(1, false), nav(15, false), nav(15, true), nav(28, false), nav(30, false)), (Key::Escape, Key::Tab, Key::BackTab, Key::Enter, Key::Other));
        assert_eq!(layout_of("KEYMAP=de-latin1\nXKBLAYOUT=de\n"), ("de".into(), "".into()));
        assert_eq!(layout_of(""), ("us".into(), "".into()));
        assert!(bit(&[0b10], KEY_ESC) && !bit(&[0b01], KEY_ESC) && !bit(&[], 5));
        // with the German layout the key left of T types z
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(&ctx, "", "", "de", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).expect("xkb data");
        assert_eq!(xkb::State::new(&map).key_get_utf8(xkb::Keycode::new(21 + 8)), "z");
    }
}
