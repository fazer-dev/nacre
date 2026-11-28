//! Music and video players (the MPRIS interface on the session bus) and the loudness of what the computer is playing.
//!
//! Players are asked on a thread of their own, only while something shows them; a player that stops answering cannot
//! stall the screen. The sound for visualizers is the output mix (never a microphone), captured with `parec` or
//! `pw-record` only while a visualizer is visible.
use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub bus: String,
    /// The application's name for itself.
    pub name: String,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub art: Option<Arc<Pixmap>>,
    /// Microseconds; 0 when unknown.
    pub length: i64,
    pub position: i64,
    /// When `position` was read.
    pub read: Option<Instant>,
    pub can_next: bool,
    pub can_previous: bool,
}
impl PartialEq for Player {
    fn eq(&self, o: &Player) -> bool {
        (&self.bus, self.playing, &self.title, &self.artist, self.length, self.can_next, self.can_previous, self.art.is_some()) == (&o.bus, o.playing, &o.title, &o.artist, o.length, o.can_next, o.can_previous, o.art.is_some()) && (self.position - o.position).abs() < 400_000
    }
}
impl Player {
    /// How far through, 0 to 1 (moving on while playing, between reads).
    pub fn progress(&self) -> Option<f32> {
        if self.length <= 0 {
            return None;
        }
        let since = if self.playing { self.read.map_or(0, |t| t.elapsed().as_micros() as i64) } else { 0 };
        Some(((self.position + since) as f32 / self.length as f32).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    PlayPause,
    Next,
    Previous,
}
impl Cmd {
    fn method(self) -> &'static str {
        match self {
            Cmd::PlayPause => "PlayPause",
            Cmd::Next => "Next",
            Cmd::Previous => "Previous",
        }
    }
}

enum Msg {
    Watch(bool),
    Send(Cmd),
}

pub struct Media {
    state: Arc<Mutex<Option<Player>>>,
    tx: Sender<Msg>,
    watching: bool,
}

fn text(v: Option<&OwnedValue>) -> String {
    let Some(v) = v else { return String::new() };
    if let Ok(s) = <&str>::try_from(v) {
        return s.chars().take(300).collect();
    }
    // artists come as a list
    v.try_clone().ok().and_then(|v| Vec::<String>::try_from(v).ok()).map(|l| l.join(", ").chars().take(300).collect()).unwrap_or_default()
}
fn number(v: Option<&OwnedValue>) -> i64 {
    v.map_or(0, |v| i64::try_from(v).or_else(|_| u64::try_from(v).map(|n| n.min(i64::MAX as u64) as i64)).unwrap_or(0))
}

fn properties(conn: &Connection, bus: &str, interface: &str) -> Option<HashMap<String, OwnedValue>> {
    conn.call_method(Some(bus), PATH, Some("org.freedesktop.DBus.Properties"), "GetAll", &(interface,)).ok()?.body().deserialize().ok()
}

/// The player to show: the one playing, else the one shown before, else the first.
fn look(conn: &Connection, previous: Option<&Player>) -> Option<Player> {
    let names: Vec<String> = conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).ok()?.body().deserialize().ok()?;
    let mut names: Vec<String> = names.into_iter().filter(|n| n.starts_with(PREFIX)).collect();
    names.sort();
    let found: Vec<(String, HashMap<String, OwnedValue>)> = names.into_iter().take(12).filter_map(|n| properties(conn, &n, PLAYER).map(|p| (n, p))).collect();
    let status = |p: &HashMap<String, OwnedValue>| text(p.get("PlaybackStatus"));
    let (bus, p) = found
        .iter()
        .find(|(_, p)| status(p) == "Playing")
        .or_else(|| found.iter().find(|(n, _)| previous.is_some_and(|q| q.bus == *n)))
        .or_else(|| found.iter().find(|(_, p)| status(p) == "Paused"))
        .or_else(|| found.first())?;
    let meta: HashMap<String, OwnedValue> = p.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| HashMap::try_from(v).ok()).unwrap_or_default();
    let name = properties(conn, bus, "org.mpris.MediaPlayer2").map(|a| text(a.get("Identity"))).filter(|s| !s.is_empty()).unwrap_or_else(|| bus.trim_start_matches(PREFIX).to_string());
    let art_url = text(meta.get("mpris:artUrl"));
    let title = text(meta.get("xesam:title"));
    // a cover on this computer (web addresses are not fetched); loaded once per song
    let art = match previous.filter(|q| q.title == title && q.art.is_some()) {
        Some(q) => q.art.clone(),
        None => art_url.starts_with("file://").then(|| glass_ui::mime::path_of(&art_url)).filter(|p| p.is_file()).and_then(|p| glass_ui::library::thumbnail(&p, 320, 320)).map(Arc::new),
    };
    let flag = |k: &str| p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
    Some(Player { bus: bus.clone(), name, playing: status(p) == "Playing", title, artist: text(meta.get("xesam:artist")), art, length: number(meta.get("mpris:length")), position: number(p.get("Position")), read: Some(Instant::now()), can_next: flag("CanGoNext"), can_previous: flag("CanGoPrevious") })
}

impl Media {
    /// Connect to the session bus (`address`: another bus, for tests).
    pub fn start(address: Option<&str>) -> Result<Media, String> {
        let builder = match address {
            Some(a) => zbus::blocking::connection::Builder::address(a),
            None => zbus::blocking::connection::Builder::session(),
        };
        let conn = builder.and_then(|b| b.method_timeout(Duration::from_secs(2)).build()).map_err(|e| format!("no session bus: {e}"))?;
        let state: Arc<Mutex<Option<Player>>> = Default::default();
        let (tx, rx) = channel();
        let shared = state.clone();
        std::thread::spawn(move || {
            let mut watch = false;
            loop {
                let got = rx.recv_timeout(Duration::from_millis(if watch { 700 } else { 60_000 }));
                match got {
                    Err(RecvTimeoutError::Disconnected) => return,
                    Ok(Msg::Watch(w)) => watch = w,
                    Ok(Msg::Send(cmd)) => {
                        let previous = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        if let Some(p) = look(&conn, previous.as_ref()) {
                            let _ = conn.call_method(Some(p.bus.as_str()), PATH, Some(PLAYER), cmd.method(), &());
                            std::thread::sleep(Duration::from_millis(80));
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if watch || matches!(got, Ok(Msg::Send(_))) {
                    let previous = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let now = look(&conn, previous.as_ref());
                    *shared.lock().unwrap_or_else(|e| e.into_inner()) = now;
                }
            }
        });
        Ok(Media { state, tx, watching: false })
    }
    /// Keep the state current (while something shows it).
    pub fn watch(&mut self, on: bool) {
        if self.watching != on {
            self.watching = on;
            let _ = self.tx.send(Msg::Watch(on));
        }
    }
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Msg::Send(cmd));
    }
    pub fn player(&self) -> Option<Player> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub const BANDS: usize = 32;
pub const WAVE: usize = 96;
const SAMPLES: usize = 1024;
const RATE: f32 = 44_100.0;

#[derive(Clone, Debug)]
pub struct Levels {
    /// Loudness of 32 pitch bands, low to high, 0 to 1.
    pub bands: [f32; BANDS],
    /// The latest stretch of the signal, -1 to 1.
    pub wave: [f32; WAVE],
    pub loud: f32,
    /// Counts updates.
    pub serial: u64,
}
impl Default for Levels {
    fn default() -> Levels {
        Levels { bands: [0.0; BANDS], wave: [0.0; WAVE], loud: 0.0, serial: 0 }
    }
}

/// In-place radix-2 FFT; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let a = -std::f32::consts::TAU / len as f32;
        let (ws, wc) = a.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut c, mut s) = (1.0f32, 0.0f32);
            for k in start..start + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * c - im[m] * s, re[m] * s + im[m] * c);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
                (c, s) = (c * wc - s * ws, c * ws + s * wc);
            }
        }
        len <<= 1;
    }
}

/// The next picture of the sound from `samples` (1024 of them), falling gently from the one before.
pub fn analyze(samples: &[i16], before: &Levels) -> Levels {
    let mut out = Levels { serial: before.serial + 1, ..Default::default() };
    if samples.len() < SAMPLES {
        return out;
    }
    let x: Vec<f32> = samples[..SAMPLES].iter().map(|&s| s as f32 / 32768.0).collect();
    out.loud = (x.iter().map(|v| v * v).sum::<f32>() / SAMPLES as f32).sqrt();
    for (k, w) in out.wave.iter_mut().enumerate() {
        *w = x[k * SAMPLES / WAVE];
    }
    let mut re: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SAMPLES as f32).cos())).collect();
    let mut im = vec![0.0; SAMPLES];
    fft(&mut re, &mut im);
    // bands spaced by pitch, 40 Hz to 16 kHz
    let (low, high) = (40.0f32, 16_000.0f32);
    for (b, level) in out.bands.iter_mut().enumerate() {
        let edge = |k: usize| low * (high / low).powf(k as f32 / BANDS as f32);
        let (a, z) = ((edge(b) * SAMPLES as f32 / RATE) as usize, (edge(b + 1) * SAMPLES as f32 / RATE).ceil() as usize);
        let top = (a.max(1)..z.max(a.max(1) + 1).min(SAMPLES / 2)).map(|i| (re[i] * re[i] + im[i] * im[i]).sqrt()).fold(0.0f32, f32::max);
        // decibels, from -60 (silent) to -8 (full)
        let db = 20.0 * (top / (SAMPLES as f32 / 4.0) + 1e-9).log10();
        let now = ((db + 60.0) / 52.0).clamp(0.0, 1.0);
        *level = now.max(before.bands[b] * 0.82 - 0.01);
    }
    out
}

/// Listens to what the computer is playing while it lives.
pub struct Audio {
    levels: Arc<Mutex<Levels>>,
    child: Child,
    ended: Arc<AtomicBool>,
}

/// The capture program: `GLASS_AUDIO_CAPTURE` (tests), else `parec`, else `pw-record`; raw 16-bit mono on its output.
fn capture_command() -> Command {
    if let Ok(p) = std::env::var("GLASS_AUDIO_CAPTURE") {
        return Command::new(p);
    }
    if glass_ui::apps::in_path("parec") {
        let mut c = Command::new("parec");
        c.args(["--device=@DEFAULT_MONITOR@", "--format=s16le", "--rate=44100", "--channels=1", "--latency-msec=25", "--client-name=Glass visualizer"]);
        return c;
    }
    let mut c = Command::new("pw-record");
    c.args(["-P", "{ stream.capture.sink = true }", "--rate", "44100", "--channels", "1", "--format", "s16", "-"]);
    c
}

impl Audio {
    pub fn start() -> Result<Audio, String> {
        let mut child = capture_command().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot listen to the sound output: {e}"))?;
        let mut out = child.stdout.take().ok_or("no sound stream")?;
        let levels: Arc<Mutex<Levels>> = Default::default();
        let ended = Arc::new(AtomicBool::new(false));
        let (shared, done) = (levels.clone(), ended.clone());
        std::thread::spawn(move || {
            let mut bytes = [0u8; SAMPLES * 2];
            while out.read_exact(&mut bytes).is_ok() {
                let samples: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                let mut l = shared.lock().unwrap_or_else(|e| e.into_inner());
                *l = analyze(&samples, &l);
            }
            done.store(true, Ordering::SeqCst);
        });
        Ok(Audio { levels, child, ended })
    }
    pub fn levels(&self) -> Levels {
        self.levels.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// The capture program stopped.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_own_band_and_silence_falls_away() {
        let tone = |hz: f32| -> Vec<i16> { (0..SAMPLES).map(|i| ((std::f32::consts::TAU * hz * i as f32 / RATE).sin() * 20000.0) as i16).collect() };
        let loudest = |l: &Levels| (0..BANDS).max_by(|&a, &b| l.bands[a].total_cmp(&l.bands[b])).unwrap();
        let low = analyze(&tone(110.0), &Levels::default());
        let high = analyze(&tone(5000.0), &Levels::default());
        assert!(loudest(&low) < 8 && loudest(&high) > 22, "{} {}", loudest(&low), loudest(&high));
        assert!(low.bands[loudest(&low)] > 0.8 && low.loud > 0.3);
        let mut l = high;
        for _ in 0..40 {
            l = analyze(&[0; SAMPLES], &l);
        }
        assert!(l.bands.iter().all(|b| *b <= 0.001) && l.loud == 0.0, "{:?}", l.bands);
        assert_eq!(analyze(&[1; 10], &l).loud, 0.0, "a short read is silence");
    }
}
