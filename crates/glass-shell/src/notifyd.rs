//! The freedesktop notification service (`org.freedesktop.Notifications`): other apps' notifications (notify-send, Discord,
//! Firefox, ...) arrive here and become Glass toasts and entries in the notification centre.
//! It runs on its own thread on the session bus; the desktop reads `Daemon::rx` every frame.
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

/// One notification as an app sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct Incoming {
    pub id: u32,
    pub app: String,
    pub icon: String,
    pub summary: String,
    pub body: String,
    /// Milliseconds before it goes away: -1 = the server decides, 0 = stays until dismissed.
    pub timeout_ms: i32,
    /// 0 low, 1 normal, 2 critical.
    pub urgency: u8,
}

/// Something the desktop wants the service to do.
#[derive(Debug)]
pub enum Cmd {
    /// A notification went away: tell the app why (1 expired, 2 dismissed by the user, 3 closed by the app).
    Closed { id: u32, reason: u32 },
}

pub const PATH: &str = "/org/freedesktop/Notifications";
pub const NAME: &str = "org.freedesktop.Notifications";

struct Service {
    tx: Sender<Incoming>,
    close_tx: Sender<u32>,
    next_id: u32,
}

/// The markup a notification body may contain (`<b>`, `<i>`, `<u>`, `<a href>`, `<img>`) reduced to plain text.
pub fn strip_markup(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            c => out.push(c),
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&").replace("<br>", "\n")
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Service {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "body-markup".into(), "icon-static".into(), "persistence".into()]
    }
    #[allow(clippy::too_many_arguments)]
    fn notify(&mut self, app_name: String, replaces_id: u32, app_icon: String, summary: String, body: String, _actions: Vec<String>, hints: HashMap<String, OwnedValue>, expire_timeout: i32) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            self.next_id
        };
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(v.clone()).ok()).unwrap_or(1).min(2);
        let _ = self.tx.send(Incoming { id, app: app_name, icon: app_icon, summary: strip_markup(&summary), body: strip_markup(&body), timeout_ms: expire_timeout, urgency });
        id
    }
    fn close_notification(&mut self, id: u32) {
        let _ = self.close_tx.send(id);
    }
    fn get_server_information(&self) -> (String, String, String, String) {
        ("Glass".into(), "glass-desktop".into(), "0.1".into(), "1.2".into())
    }
}

/// A running service: notifications arrive on `rx`, closes requested by the app on `close_rx`.
pub struct Daemon {
    pub rx: Receiver<Incoming>,
    pub close_rx: Receiver<u32>,
    conn: Connection,
}
impl Daemon {
    /// Tell the app a notification is gone (`NotificationClosed`).
    pub fn closed(&self, id: u32, reason: u32) {
        let _ = self.conn.emit_signal(None::<&str>, PATH, NAME, "NotificationClosed", &(id, reason));
    }
}

/// Claim `org.freedesktop.Notifications` on the session bus (or on the bus at `address`). Fails, harmlessly, if another
/// notification service already owns the name (for example when Glass runs inside another desktop).
pub fn start(address: Option<&str>) -> Result<Daemon, String> {
    let (tx, rx) = channel();
    let (close_tx, close_rx) = channel();
    let svc = Service { tx, close_tx, next_id: 0 };
    let builder = match address {
        Some(a) => zbus::blocking::connection::Builder::address(a),
        None => zbus::blocking::connection::Builder::session(),
    }
    .map_err(|e| format!("bus: {e}"))?;
    let conn = builder
        .name(NAME)
        .map_err(|e| format!("name: {e}"))?
        .serve_at(PATH, svc)
        .map_err(|e| format!("serve: {e}"))?
        .build()
        .map_err(|e| format!("could not own {NAME}: {e}"))?;
    Ok(Daemon { rx, close_rx, conn })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(strip_markup("<b>Hello</b> <i>world</i> &amp; <a href=\"x\">link</a>"), "Hello world & link");
        assert_eq!(strip_markup("5 &lt; 6 &gt; 4"), "5 < 6 > 4");
        assert_eq!(strip_markup("plain"), "plain");
    }
}
