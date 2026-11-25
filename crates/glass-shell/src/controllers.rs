//! Game controllers: which are connected (from the kernel's input device list), their battery, and a live view of the
//! buttons and sticks through the joystick interface (`/dev/input/jsN`, readable by the logged-in user on a normal system).
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Controller {
    pub name: String,
    /// "Bluetooth", "USB" or "Other".
    pub connection: String,
    /// `/dev/input/jsN`, if the kernel made one.
    pub js: Option<String>,
    /// Hardware address / serial (used to find the battery).
    pub uniq: String,
    pub battery: Option<u8>,
}

/// Controllers in the text of `/proc/bus/input/devices`: devices with a joystick handler (`jsN`) that are not accelerometers
/// or touchpads that some controllers expose next to their buttons.
pub fn parse_devices(text: &str) -> Vec<Controller> {
    let mut out = vec![];
    for block in text.split("\n\n") {
        let (mut name, mut bus, mut handlers, mut uniq) = (String::new(), String::new(), String::new(), String::new());
        for l in block.lines() {
            if let Some(v) = l.strip_prefix("N: Name=") {
                name = v.trim_matches('"').to_string();
            } else if let Some(v) = l.strip_prefix("I: Bus=") {
                bus = v.split_whitespace().next().unwrap_or("").to_string();
            } else if let Some(v) = l.strip_prefix("H: Handlers=") {
                handlers = v.to_string();
            } else if let Some(v) = l.strip_prefix("U: Uniq=") {
                uniq = v.trim().to_string();
            }
        }
        let Some(js) = handlers.split_whitespace().find(|h| h.starts_with("js") && h[2..].chars().all(|c| c.is_ascii_digit())) else { continue };
        let lower = name.to_lowercase();
        if lower.contains("motion sensors") || lower.contains("touchpad") || lower.contains("accelerometer") {
            continue;
        }
        let connection = match bus.as_str() {
            "0005" => "Bluetooth",
            "0003" => "USB",
            _ => "Other",
        };
        out.push(Controller { name, connection: connection.into(), js: Some(format!("/dev/input/{js}")), uniq, battery: None });
    }
    out
}

pub fn list() -> Vec<Controller> {
    let mut v = std::fs::read_to_string("/proc/bus/input/devices").map(|t| parse_devices(&t)).unwrap_or_default();
    for c in v.iter_mut() {
        c.battery = battery_in(&c.uniq, std::path::Path::new("/sys/class/power_supply"));
    }
    v
}

/// Battery percentage of a controller: a power supply whose name contains the controller's address (as the kernel's
/// hid drivers name them, e.g. `ps-controller-battery-aa:bb:cc:dd:ee:ff`).
pub fn battery_in(uniq: &str, power_supply: &std::path::Path) -> Option<u8> {
    if uniq.len() < 8 {
        return None;
    }
    let needle = uniq.to_lowercase();
    for e in std::fs::read_dir(power_supply).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if name.contains(&needle) || name.contains(&needle.replace(':', "")) {
            if let Ok(c) = std::fs::read_to_string(e.path().join("capacity")) {
                return c.trim().parse().ok();
            }
        }
    }
    None
}

/// One event of the Linux joystick API (8 bytes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JsEvent {
    pub value: i16,
    pub kind: u8,
    pub number: u8,
}
pub fn parse_js(bytes: &[u8]) -> Vec<JsEvent> {
    bytes.chunks_exact(8).map(|c| JsEvent { value: i16::from_ne_bytes([c[4], c[5]]), kind: c[6], number: c[7] }).collect()
}

/// What the live tester shows: which buttons are down and where the sticks are (-1..1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pad {
    pub buttons: Vec<bool>,
    pub axes: Vec<f32>,
}
impl Pad {
    pub fn apply(&mut self, ev: &[JsEvent]) {
        for e in ev {
            let n = e.number as usize;
            match e.kind & 0x7f {
                1 => {
                    if self.buttons.len() <= n {
                        self.buttons.resize(n + 1, false);
                    }
                    self.buttons[n] = e.value != 0;
                }
                2 => {
                    if self.axes.len() <= n {
                        self.axes.resize(n + 1, 0.0);
                    }
                    self.axes[n] = (e.value as f32 / 32767.0).clamp(-1.0, 1.0);
                }
                _ => {}
            }
        }
    }
}

/// A non-blocking reader on one joystick device.
pub struct Tester {
    file: std::fs::File,
    pub pad: Pad,
    pub path: String,
}
impl Tester {
    pub fn open(path: &str) -> Option<Tester> {
        let file = std::fs::OpenOptions::new().read(true).custom_flags(0o4000 /* O_NONBLOCK */).open(path).ok()?;
        Some(Tester { file, pad: Pad::default(), path: path.into() })
    }
    /// Read everything waiting; returns true if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut buf = [0u8; 8 * 64];
        let mut changed = false;
        while let Ok(n) = self.file.read(&mut buf) {
            if n == 0 {
                break;
            }
            self.pad.apply(&parse_js(&buf[..n]));
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICES: &str = "I: Bus=0019 Vendor=0000 Product=0001 Version=0000\nN: Name=\"Power Button\"\nU: Uniq=\nH: Handlers=kbd event1\n\nI: Bus=0005 Vendor=054c Product=0ce6 Version=8111\nN: Name=\"Wireless Controller\"\nP: Phys=aa:bb:cc:dd:ee:ff\nU: Uniq=a0:b1:c2:d3:e4:f5\nH: Handlers=event21 js0\n\nI: Bus=0005 Vendor=054c Product=0ce6 Version=8111\nN: Name=\"Wireless Controller Motion Sensors\"\nU: Uniq=a0:b1:c2:d3:e4:f5\nH: Handlers=event22 js1\n\nI: Bus=0003 Vendor=045e Product=028e Version=0110\nN: Name=\"Microsoft X-Box 360 pad\"\nU: Uniq=\nH: Handlers=event23 js2\n";

    #[test]
    fn controllers_are_found_by_their_joystick_handler() {
        let c = parse_devices(DEVICES);
        assert_eq!(c.len(), 2, "keyboards, buttons and motion sensors are not controllers: {c:?}");
        assert_eq!((c[0].name.as_str(), c[0].connection.as_str(), c[0].js.as_deref()), ("Wireless Controller", "Bluetooth", Some("/dev/input/js0")));
        assert_eq!((c[1].connection.as_str(), c[1].js.as_deref()), ("USB", Some("/dev/input/js2")));
    }
    #[test]
    fn battery_is_found_by_the_controllers_address() {
        let d = std::env::temp_dir().join(format!("glass-ps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("ps-controller-battery-a0:b1:c2:d3:e4:f5")).unwrap();
        std::fs::write(d.join("ps-controller-battery-a0:b1:c2:d3:e4:f5/capacity"), "73\n").unwrap();
        std::fs::create_dir_all(d.join("BAT0")).unwrap();
        std::fs::write(d.join("BAT0/capacity"), "50\n").unwrap();
        assert_eq!(battery_in("a0:b1:c2:d3:e4:f5", &d), Some(73));
        assert_eq!(battery_in("", &d), None, "no address, no guess");
        assert_eq!(battery_in("11:22:33:44:55:66", &d), None);
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn joystick_events_move_the_sticks_and_press_the_buttons() {
        let ev = |value: i16, kind: u8, number: u8| -> [u8; 8] { let v = value.to_ne_bytes(); [0, 0, 0, 0, v[0], v[1], kind, number] };
        let mut bytes = vec![];
        bytes.extend(ev(1, 1, 0));
        bytes.extend(ev(32767, 2, 1));
        bytes.extend(ev(-16384, 2, 3));
        bytes.extend(ev(1, 0x81, 2)); // an initial-state event (flag 0x80) for button 2
        let mut pad = Pad::default();
        pad.apply(&parse_js(&bytes));
        assert!(pad.buttons[0] && !pad.buttons[1] && pad.buttons[2]);
        assert!((pad.axes[1] - 1.0).abs() < 1e-4 && (pad.axes[3] + 0.5).abs() < 0.01 && pad.axes[0] == 0.0);
        pad.apply(&parse_js(&ev(0, 1, 0)));
        assert!(!pad.buttons[0], "released");
        assert_eq!(parse_js(&[1, 2, 3]).len(), 0, "a partial event is ignored");
    }
}
