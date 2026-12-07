//! Screen recording: the composed screen, a frame at a time, into `ffmpeg` (which makes the video file). A writer
//! thread keeps the video at a steady rate by repeating the latest picture when the desktop has not changed.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const FPS: u32 = 30;

pub struct Recorder {
    tx: Option<SyncSender<Arc<Vec<u8>>>>,
    thread: Option<std::thread::JoinHandle<Result<(), String>>>,
    pub path: PathBuf,
    pub started: Instant,
    last: Instant,
    size: (u32, u32),
}

/// Is `ffmpeg` there?
pub fn available() -> bool {
    Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

impl Recorder {
    /// Start a video of `w` × `h` pictures in `path`. `ffmpeg_args` is for tests (another encoder).
    pub fn start(path: &Path, w: u32, h: u32, ffmpeg: &str) -> Result<Recorder, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut child = Command::new(ffmpeg)
            .args(["-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-framerate", &FPS.to_string(), "-i", "-"])
            // (even sizes, and nothing wider than full HD: a video of a 4K screen would be too much to write)
            .args(["-vf", "scale='min(1920,iw)':-2,format=yuv420p", "-c:v", "libx264", "-preset", "veryfast", "-crf", "24", "-movflags", "+faststart"])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("ffmpeg could not start ({e})"))?;
        let mut stdin = child.stdin.take().ok_or("no pipe to ffmpeg")?;
        let (tx, rx) = sync_channel::<Arc<Vec<u8>>>(2);
        let thread = std::thread::spawn(move || {
            let step = Duration::from_micros(1_000_000 / u64::from(FPS));
            let (mut latest, mut next) = (None::<Arc<Vec<u8>>>, Instant::now());
            let mut failed = None;
            // until the sender goes away: the newest picture, written at a steady rate
            loop {
                match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(f) => {
                        latest = Some(f);
                        while let Ok(f) = rx.try_recv() {
                            latest = Some(f);
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                while Instant::now() >= next {
                    if let Some(f) = &latest {
                        if let Err(e) = stdin.write_all(f) {
                            failed = Some(e.to_string());
                            break;
                        }
                    }
                    next += step;
                }
                if failed.is_some() {
                    break;
                }
            }
            drop(stdin);
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            match failed {
                Some(e) if !out.status.success() => Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or(&e).to_string()),
                _ if !out.status.success() => Err(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("ffmpeg failed").to_string()),
                _ => Ok(()),
            }
        });
        let now = Instant::now();
        Ok(Recorder { tx: Some(tx), thread: Some(thread), path: path.to_path_buf(), started: now, last: now - Duration::from_secs(1), size: (w, h) })
    }
    /// Is the next picture wanted now (a steady rate: the screen is only read that often)?
    pub fn due(&self) -> bool {
        self.last.elapsed() >= Duration::from_micros(1_000_000 / u64::from(FPS))
    }
    pub fn size(&self) -> (u32, u32) {
        self.size
    }
    /// The screen now (RGBA, the size the video was started with). Dropped if the writer is behind.
    pub fn frame(&mut self, rgba: Vec<u8>) {
        self.last = Instant::now();
        if let Some(tx) = &self.tx {
            if let Err(TrySendError::Disconnected(_)) = tx.try_send(Arc::new(rgba)) {
                self.tx = None;
            }
        }
    }
    /// Finish the file.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        self.tx = None;
        let result = self.thread.take().map(|t| t.join().unwrap_or_else(|_| Err("the recorder stopped".into()))).unwrap_or(Ok(()));
        result.map(|()| self.path.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A recording of a few coloured pictures becomes a video file of about the right length.
    #[test]
    fn pictures_become_a_video() {
        if !available() {
            eprintln!("[SKIP] ffmpeg is not installed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nacre-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("test.mp4");
        let (w, h) = (320u32, 180u32);
        let mut r = Recorder::start(&path, w, h, "ffmpeg").unwrap();
        for i in 0..15u32 {
            let px: Vec<u8> = (0..w * h).flat_map(|p| [(p % 251) as u8, (i * 16) as u8, 90, 255]).collect();
            while !r.due() {
                std::thread::sleep(Duration::from_millis(2));
            }
            r.frame(px);
        }
        std::thread::sleep(Duration::from_millis(300));
        let saved = r.stop().unwrap();
        assert!(std::fs::metadata(&saved).unwrap().len() > 1000, "a video file was written");
        let probe = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"]).arg(&saved).output();
        if let Ok(p) = probe {
            let secs: f64 = String::from_utf8_lossy(&p.stdout).trim().parse().unwrap_or(0.0);
            assert!((0.4..2.5).contains(&secs), "about a second of video, got {secs}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
