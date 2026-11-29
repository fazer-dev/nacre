//! Saved computers and the Moonlight command lines made from them.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SIZES: [(&str, &str); 4] = [("720p", "1280x720"), ("1080p", "1920x1080"), ("1440p", "2560x1440"), ("4K", "3840x2160")];
pub const RATES: [u16; 4] = [30, 60, 90, 120];
/// The program of the Flatpak of Moonlight.
pub const MOONLIGHT_FLATPAK: &str = "com.moonlight_stream.Moonlight";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Computer {
    pub id: u32,
    pub name: String,
    pub address: String,
    /// The Sunshine application to open ("Desktop" shows the whole screen).
    pub app: String,
    /// Index into `SIZES`.
    pub size: usize,
    pub fps: u16,
    /// Megabits per second; 0 lets Moonlight choose.
    pub bitrate: u16,
    pub fullscreen: bool,
    /// The pointer goes where you point (right for desktops; off for games that capture the mouse).
    pub desktop_mouse: bool,
    /// Sound plays on the other computer as well.
    pub sound_there: bool,
}
impl Default for Computer {
    fn default() -> Self {
        Computer { id: 0, name: String::new(), address: String::new(), app: "Desktop".into(), size: 1, fps: 60, bitrate: 0, fullscreen: true, desktop_mouse: true, sound_there: false }
    }
}

/// A host name or address that cannot be mistaken for an option.
pub fn valid_address(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:%[]".contains(c))
}

impl Computer {
    pub fn title(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }
    pub fn check(&self) -> Result<(), String> {
        if !valid_address(&self.address) {
            return Err("Give the other computer's name or address (letters, numbers, dots and hyphens).".into());
        }
        if self.app.trim().is_empty() || self.app.starts_with('-') || self.app.chars().any(char::is_control) {
            return Err("Name the application to open, such as Desktop.".into());
        }
        Ok(())
    }
    /// The words after the program for `moonlight stream`.
    pub fn stream(&self) -> Result<Vec<String>, String> {
        self.check()?;
        let mut a: Vec<String> = vec!["stream".into(), self.address.clone(), self.app.clone(), "--resolution".into(), SIZES[self.size.min(SIZES.len() - 1)].1.into(), "--fps".into(), self.fps.clamp(10, 240).to_string()];
        if self.bitrate > 0 {
            a.extend(["--bitrate".into(), (u32::from(self.bitrate.min(500)) * 1000).to_string()]);
        }
        a.extend(["--display-mode".into(), if self.fullscreen { "fullscreen" } else { "windowed" }.into()]);
        a.push(if self.desktop_mouse { "--absolute-mouse" } else { "--no-absolute-mouse" }.into());
        a.push(if self.sound_there { "--audio-on-host" } else { "--no-audio-on-host" }.into());
        Ok(a)
    }
}

/// The saved computers (`remote.json` in the Nacre configuration folder).
pub struct Book {
    file: PathBuf,
    pub computers: Vec<Computer>,
}
impl Book {
    /// A damaged file is set aside, never overwritten.
    pub fn load(config: &Path) -> (Book, Option<String>) {
        let file = config.join("remote.json");
        let (computers, notice) = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Vec<Computer>>(&text) {
                Ok(c) => (c, None),
                Err(_) => {
                    let aside = file.with_extension(format!("json.damaged-{}", std::process::id()));
                    let kept = std::fs::rename(&file, &aside).is_ok();
                    (vec![], Some(if kept { format!("The saved computers could not be read. The file was kept as {}", aside.display()) } else { "The saved computers could not be read.".into() }))
                }
            },
            Err(_) => (vec![], None),
        };
        (Book { file, computers }, notice)
    }
    fn write(&self) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Not saved: {e}");
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d).map_err(fail)?;
        }
        let part = self.file.with_extension("json.new");
        std::fs::write(&part, serde_json::to_string_pretty(&self.computers).map_err(|e| format!("Not saved: {e}"))?).map_err(fail)?;
        std::fs::rename(part, &self.file).map_err(fail)
    }
    /// Add (id 0) or replace; returns its id.
    pub fn save(&mut self, mut computer: Computer) -> Result<u32, String> {
        computer.check()?;
        if computer.id == 0 || !self.computers.iter().any(|c| c.id == computer.id) {
            computer.id = self.computers.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        }
        let id = computer.id;
        match self.computers.iter_mut().find(|c| c.id == id) {
            Some(c) => *c = computer,
            None => self.computers.push(computer),
        }
        self.computers.sort_by_key(|c| c.title().to_lowercase());
        self.write()?;
        Ok(id)
    }
    pub fn delete(&mut self, id: u32) -> Result<(), String> {
        self.computers.retain(|c| c.id != id);
        self.write()
    }
}

/// Four digits, from the system's random numbers.
pub fn pin() -> Result<String, String> {
    use std::io::Read;
    let mut b = [0u8; 4];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| format!("No random numbers: {e}"))?;
    Ok(format!("{:04}", u32::from_le_bytes(b) % 10_000))
}
/// Application names in the output of `moonlight list`.
pub fn apps(output: &str) -> Vec<String> {
    output.lines().map(str::trim).filter(|l| !l.is_empty() && l.len() <= 80 && !l.starts_with('-') && !l.chars().any(char::is_control) && !l.contains(" - ") && !l.contains("Qt ") && !l.ends_with("...") && !l.contains("::")).map(str::to_string).take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_cannot_be_turned_into_options() {
        let c = Computer { address: "studio.t.ts.net".into(), bitrate: 40, size: 2, fps: 120, fullscreen: false, ..Default::default() };
        assert_eq!(c.stream().unwrap().join(" "), "stream studio.t.ts.net Desktop --resolution 2560x1440 --fps 120 --bitrate 40000 --display-mode windowed --absolute-mouse --no-audio-on-host");
        for bad in [Computer { address: "--pin".into(), ..c.clone() }, Computer { address: "a b".into(), ..c.clone() }, Computer { app: "-x".into(), ..c.clone() }, Computer { app: " ".into(), ..c.clone() }] {
            assert!(bad.stream().is_err(), "{bad:?}");
        }
        let p = pin().unwrap();
        assert!(p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(apps("Desktop\nSteam Big Picture\n\n00:00:01 - SDL Info (0): x\n"), ["Desktop", "Steam Big Picture"]);
    }
}
