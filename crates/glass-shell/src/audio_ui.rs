//! Choosing where sound plays and which microphone records, inside Quick Settings. A child module of `desktop`.
use super::*;
use crate::services::{Cmd, Sink};

const ROW: f32 = 34.0;
const CAPTION: f32 = 26.0;

/// One row of the device view.
#[derive(Clone, Debug, PartialEq)]
pub enum Device {
    Output(String),
    Input(String),
    /// More than fit: the rest are in Settings.
    More,
}

impl Desktop {
    /// The back button of the device view.
    pub fn audio_back_rect(&self) -> Rect {
        let r = self.qs_rect();
        Rect::new(r.x + 12.0, r.y + 12.0, 76.0, 30.0)
    }
    /// The rows of the device view: where each device is (the one in use first marked in the list itself).
    pub fn audio_rows(&self) -> Vec<(Device, Rect)> {
        let r = self.qs_rect();
        let room = ((r.h - 54.0 - 2.0 * CAPTION - 12.0) / ROW).floor().max(2.0) as usize;
        let (out, inp) = (self.sys.sinks.len(), self.sys.sources.len());
        // shared between the two lists, neither crowding the other out
        let more = out + inp > room;
        let room = if more { room - 1 } else { room };
        let outs = out.min(room.saturating_sub(inp.min(room / 2)).max(1));
        let ins = inp.min(room - outs.min(room));
        let row = |y: f32| Rect::new(r.x + 12.0, y, r.w - 24.0, ROW - 2.0);
        let mut y = r.y + 50.0 + CAPTION;
        let mut v = vec![];
        for s in self.sys.sinks.iter().take(outs) {
            v.push((Device::Output(s.name.clone()), row(y)));
            y += ROW;
        }
        y += CAPTION + if out == 0 { ROW } else { 0.0 };
        for s in self.sys.sources.iter().take(ins) {
            v.push((Device::Input(s.name.clone()), row(y)));
            y += ROW;
        }
        if more {
            v.push((Device::More, row(y)));
        }
        v
    }
    pub(super) fn draw_audio_view(&mut self, c: &mut Canvas) {
        let t = self.tokens.clone();
        let r = self.qs_rect();
        let back = self.audio_back_rect();
        if self.ui.button(c, &t, 9030, back, "‹ Back", false) {
            self.qs_audio = false;
            return;
        }
        c.text(back.right() + 14.0, back.y + 20.0, "Sound devices", 15.0, true, t.text);
        let rows = self.audio_rows();
        let first_input = rows.iter().find(|x| matches!(x.0, Device::Input(_))).map(|x| x.1.y);
        let outputs_end = rows.iter().filter(|x| matches!(x.0, Device::Output(_))).map(|x| x.1.y + ROW).fold(r.y + 50.0 + CAPTION, f32::max);
        c.text(r.x + 20.0, r.y + 68.0, "OUTPUT", 11.0, true, t.text_dim);
        let input_caption = first_input.map_or(outputs_end + if self.sys.sinks.is_empty() { ROW } else { 0.0 } + 18.0, |y| y - 8.0);
        c.text(r.x + 20.0, input_caption, "MICROPHONE", 11.0, true, t.text_dim);
        if self.sys.sinks.is_empty() {
            c.text(r.x + 20.0, r.y + 50.0 + CAPTION + 20.0, "No output found", 13.0, false, t.text_dim);
        }
        if self.sys.sources.is_empty() {
            c.text(r.x + 20.0, input_caption + 28.0, "No microphone found", 13.0, false, t.text_dim);
        }
        let mut chosen = None;
        for (k, (device, row)) in rows.iter().enumerate() {
            let found = |list: &[Sink], name: &str| list.iter().find(|s| s.name == name).map(|s| (s.desc.clone(), s.default));
            let (label, on) = match device {
                Device::Output(n) => found(&self.sys.sinks, n).unwrap_or_default(),
                Device::Input(n) => found(&self.sys.sources, n).unwrap_or_default(),
                Device::More => ("More in Settings…".to_string(), false),
            };
            let id = 9031 + k as u32;
            self.ui.ids.push(id);
            let hov = self.ui.hover(*row);
            if on {
                c.fill_rrect(*row, 9.0, [t.accent[0], t.accent[1], t.accent[2], 60]);
            } else if hov || self.ui.focus == Some(id) {
                c.fill_rrect(*row, 9.0, t.wash(24));
            }
            let dot = (row.x + 18.0, row.y + row.h / 2.0);
            if *device != Device::More {
                c.fill_circle(dot.0, dot.1, 7.0, if on { t.accent } else { t.wash(60) });
                if on {
                    c.fill_circle(dot.0, dot.1, 2.8, t.accent_text);
                }
            }
            let label = c.ellipsize(&label, 13.5, on, row.w - 46.0);
            c.text(row.x + 34.0, row.y + row.h / 2.0 + 4.5, &label, 13.5, on, t.text);
            if (hov && self.ui.clicked) || (self.ui.focus == Some(id) && self.ui.activate) {
                chosen = Some(device.clone());
            }
        }
        match chosen {
            Some(Device::Output(n)) => self.svc(Cmd::SetSink(n)),
            Some(Device::Input(n)) => self.svc(Cmd::SetSource(n)),
            Some(Device::More) => self.open_settings_page(P_SOUND),
            None => {}
        }
        if let Some(e) = &self.sys.error {
            let e = c.ellipsize(e, 12.0, false, r.w - 40.0);
            c.text(r.x + 20.0, r.bottom() - 10.0, &e, 12.0, false, t.danger);
        }
        if self.ui.tab {
            let ids = self.ui.ids.clone();
            if !ids.is_empty() {
                let pos = self.ui.focus.and_then(|f| ids.iter().position(|&i| i == f));
                self.ui.focus = Some(ids[pos.map(|p| (p + 1) % ids.len()).unwrap_or(0)]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{FakeBackend, Services};
    use glass_ui::canvas::Canvas;
    use std::sync::{Arc, Mutex};

    #[test]
    fn output_and_microphone_are_chosen_from_quick_settings() {
        let dir = std::env::temp_dir().join(format!("nacre-audio-{}", std::process::id()));
        // SAFETY: shell tests that read the settings folder run one at a time
        unsafe { std::env::set_var("GLASS_CONFIG_DIR", &dir) };
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut d = Desktop::new(1280, 800, Settings { reduced_motion: true, ..Default::default() });
        d.attach_services(Services::start(Box::new(FakeBackend::new(log.clone()))));
        let mut c = Canvas::new(1280, 800);
        let run = |d: &mut Desktop, c: &mut Canvas| {
            for _ in 0..3 {
                d.poll_services();
                d.frame(40.0, c);
            }
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while d.sys.sources.is_empty() && std::time::Instant::now() < end {
            run(&mut d, &mut c);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let click = |d: &mut Desktop, c: &mut Canvas, r: Rect| {
            d.pointer_move(r.x + r.w / 2.0, r.y + r.h / 2.0);
            run(d, c);
            d.pointer_button(true);
            d.frame(16.0, c);
            d.pointer_button(false);
            run(d, c);
        };
        d.toggle_quick_settings();
        run(&mut d, &mut c);
        let more = d.qs_layout().vol_more.expect("a way to the devices");
        click(&mut d, &mut c, more);
        assert!(d.qs_audio && d.qs_open);
        if let Ok(shots) = std::env::var("GLASS_SHOTS") {
            std::fs::create_dir_all(&shots).unwrap();
            c.save_png(&std::path::Path::new(&shots).join("audio-devices.png")).unwrap();
        }
        let q = d.qs_rect();
        for (device, r) in d.audio_rows() {
            assert!(r.x >= q.x && r.right() <= q.right() && r.bottom() <= q.bottom(), "{device:?} {r:?} {q:?}");
        }
        for want in [Device::Output("fake.headset".into()), Device::Input("fake.headset-mic".into())] {
            let r = d.audio_rows().into_iter().find(|x| x.0 == want).unwrap().1;
            click(&mut d, &mut c, r);
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while log.lock().unwrap().len() < 2 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let sent = log.lock().unwrap().clone();
        assert!(sent.contains(&Cmd::SetSink("fake.headset".into())) && sent.contains(&Cmd::SetSource("fake.headset-mic".into())), "{sent:?}");
        run(&mut d, &mut c);
        assert!(d.sys.sinks.iter().any(|s| s.default && s.name == "fake.headset"));
        // Escape goes back, then closes; opening again starts on the first page
        d.key_escape();
        assert!(d.qs_open && !d.qs_audio);
        click(&mut d, &mut c, more);
        d.toggle_quick_settings();
        d.toggle_quick_settings();
        assert!(d.qs_open && !d.qs_audio);
        // many devices still fit
        d.sys.sinks = (0..9).map(|i| Sink { name: format!("o{i}"), desc: format!("A very long output device name number {i} that cannot fit on one row"), default: i == 0 }).collect();
        d.sys.sources = (0..6).map(|i| Sink { name: format!("i{i}"), desc: format!("Input {i}"), default: i == 0 }).collect();
        d.qs_audio = true;
        let q = d.qs_rect();
        let rows = d.audio_rows();
        assert!(rows.iter().any(|x| x.0 == Device::More) && rows.iter().any(|x| matches!(x.0, Device::Input(_))));
        assert!(rows.iter().all(|x| x.1.bottom() <= q.bottom()), "{rows:?} {q:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
