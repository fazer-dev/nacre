//! Animated wallpapers: a video or animated picture decoded by ffmpeg, cropped and scaled to the screen, looping.
//! ffmpeg does the work in its own process (so a slow or broken file can never stall the desktop); frames arrive through a pipe
//! at the wanted frame rate. Pausing simply stops reading, which stops ffmpeg through back-pressure (no CPU used).
use crate::wallpaper::{crop_rect, Crop};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct Player {
    child: Child,
    frame: Arc<Mutex<Option<Vec<u8>>>>,
    serial: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    pub size: (u32, u32),
    seen: u64,
}

/// (width, height) of the first video stream.
pub fn probe(path: &Path) -> Option<(u32, u32)> {
    let out = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0"]).arg(path).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let t = String::from_utf8_lossy(&out.stdout);
    let (w, h) = t.lines().next()?.trim().split_once(',')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// The ffmpeg video filter that crops the picture like `crop` for a `w` x `h` screen and scales it.
pub fn filter(src: (u32, u32), w: u32, h: u32, crop: Crop, fps: u32) -> String {
    let (x, y, cw, ch) = crop_rect(src.0 as f32, src.1 as f32, w as f32 / h as f32, crop);
    // ffmpeg's yuv formats need even sizes and offsets
    let (size, off) = (|v: f32| ((v.round() as u32) & !1).max(2), |v: f32| (v.round() as u32) & !1);
    format!("fps={fps},crop={}:{}:{}:{},scale={w}:{h}:flags=bicubic,format=rgba", size(cw), size(ch), off(x), off(y))
}

impl Player {
    pub fn start(path: &Path, w: u32, h: u32, crop: Crop, fps: u32) -> Option<Player> {
        let src = probe(path)?;
        let vf = filter(src, w, h, crop, fps.clamp(5, 60));
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-re", "-stream_loop", "-1", "-i"])
            .arg(path)
            .args(["-an", "-sn", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let (frame, serial, paused, stop) = (Arc::new(Mutex::new(None)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (f2, s2, p2, st2) = (frame.clone(), serial.clone(), paused.clone(), stop.clone());
        let n = (w * h * 4) as usize;
        std::thread::spawn(move || {
            let mut buf = vec![0u8; n];
            while !st2.load(Ordering::Relaxed) {
                if p2.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    continue;
                }
                if out.read_exact(&mut buf).is_err() {
                    break;
                }
                *f2.lock().unwrap() = Some(buf.clone());
                s2.fetch_add(1, Ordering::Relaxed);
            }
        });
        Some(Player { child, frame, serial, paused, stop, size: (w, h), seen: 0 })
    }
    pub fn set_paused(&self, p: bool) {
        self.paused.store(p, Ordering::Relaxed);
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }
    /// A new frame since the last call (RGBA, `size.0 * size.1 * 4` bytes).
    pub fn take_frame(&mut self) -> Option<Vec<u8>> {
        let s = self.serial.load(Ordering::Relaxed);
        if s == self.seen {
            return None;
        }
        self.seen = s;
        self.frame.lock().unwrap().take()
    }
    pub fn frames_decoded(&self) -> u64 {
        self.serial.load(Ordering::Relaxed)
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_clip(name: &str, size: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("glass-clip-{name}-{}.mp4", std::process::id()));
        // a 3 s clip: red for the first half, blue after (so frames visibly change), at 10 fps
        let st = Command::new("ffmpeg").args(["-v", "error", "-y", "-filter_complex"]).arg(format!("color=c=red:s={size}:r=10:d=1.5,format=yuv420p[a];color=c=blue:s={size}:r=10:d=1.5,format=yuv420p[b];[a][b]concat=n=2:v=1[o]")).args(["-map", "[o]", "-c:v", "libx264"]).arg(&p).status().expect("ffmpeg");
        assert!(st.success());
        p
    }

    #[test]
    fn the_filter_crops_to_the_screens_shape_and_scales() {
        let f = filter((1920, 1080), 800, 1280, Crop::default(), 24);
        // a portrait screen takes a 675x1080 slice (even numbers) from the middle of a 16:9 video
        assert_eq!(f, "fps=24,crop=674:1080:622:0,scale=800:1280:flags=bicubic,format=rgba");
        assert_eq!(filter((1920, 1080), 1920, 1080, Crop::default(), 30), "fps=30,crop=1920:1080:0:0,scale=1920:1080:flags=bicubic,format=rgba");
    }

    #[test]
    fn a_clip_plays_cropped_loops_and_pauses_without_decoding() {
        let clip = make_clip("play", "320x180");
        assert_eq!(probe(&clip), Some((320, 180)));
        let mut p = Player::start(&clip, 160, 90, Crop::default(), 10).expect("ffmpeg starts");
        let mut seen: Vec<[u8; 3]> = vec![];
        let t0 = std::time::Instant::now();
        while t0.elapsed() < std::time::Duration::from_secs(8) && seen.len() < 40 {
            if let Some(f) = p.take_frame() {
                assert_eq!(f.len(), 160 * 90 * 4, "frames are exactly the screen size");
                seen.push([f[0], f[1], f[2]]);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(seen.len() >= 10, "frames arrive: {}", seen.len());
        let reds = seen.iter().filter(|c| c[0] > 150 && c[2] < 90).count();
        let blues = seen.iter().filter(|c| c[2] > 150 && c[0] < 90).count();
        assert!(reds > 0 && blues > 0, "the picture changes over time: {reds} red, {blues} blue frames");
        // it loops: after the 3 s clip ends more frames keep coming
        let before = p.frames_decoded();
        p.set_paused(true);
        std::thread::sleep(std::time::Duration::from_millis(300));
        let at_pause = p.frames_decoded();
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(p.frames_decoded() <= at_pause + 1, "paused: no new frames ({at_pause} -> {})", p.frames_decoded());
        p.set_paused(false);
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(p.frames_decoded() > at_pause, "playing again ({before})");
        drop(p);
        let _ = std::fs::remove_file(clip);
    }
}
