//! Sound packs: your own versions of the interface sounds, which of them are heard, making new ones with a small
//! synthesiser, and moving packs between computers as one file.
//!
//! Choices are in `sounds.json` in the settings folder; a pack is a folder `sound-packs/<name>/` holding `<sound>.wav`
//! for the sounds it replaces. Sounds a pack does not replace stay as they are.
use crate::sound::{ALL, Sfx};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The built-in pack's name in lists.
pub const BUILT_IN: &str = "Nacre";
/// Limits on one sound and on a whole pack.
pub const MAX_SOUND: usize = 4 << 20;
pub const MAX_PACK: usize = 32 << 20;
const MAGIC: &[u8] = b"NACRESOUNDS1\n";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The pack in use; empty for the built-in one.
    pub pack: String,
    /// Sounds that are not played.
    pub muted: BTreeSet<String>,
}
impl Choices {
    pub fn load(config: &Path) -> Choices {
        let mut c: Choices = std::fs::read_to_string(config.join("sounds.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if !c.pack.is_empty() && !valid_name(&c.pack) {
            c.pack.clear();
        }
        c
    }
    pub fn save(&self, config: &Path) -> Result<(), String> {
        std::fs::create_dir_all(config).map_err(|e| e.to_string())?;
        std::fs::write(config.join("sounds.json"), serde_json::to_string_pretty(self).map_err(|e| e.to_string())?).map_err(|e| format!("Could not save the choice: {e}"))
    }
}

/// A pack's name is also its folder's: letters, digits, spaces, hyphens and underscores.
pub fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n == n.trim() && n.chars().count() <= 40 && n.chars().all(|c| c.is_alphanumeric() || " -_".contains(c)) && !n.eq_ignore_ascii_case(BUILT_IN)
}
pub fn dir(config: &Path, pack: &str) -> PathBuf {
    config.join("sound-packs").join(pack)
}
/// Your packs, by name.
pub fn list(config: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(config.join("sound-packs")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| valid_name(n)).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}
/// A new pack, starting as a copy of `from` (empty: nothing replaced yet).
pub fn create(config: &Path, name: &str, from: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("Use letters, digits, spaces, - or _ for the name (not \"Nacre\")".into());
    }
    let to = dir(config, name);
    if to.exists() {
        return Err("There is already a pack with that name".into());
    }
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    if valid_name(from) {
        for (_, sound, _) in ALL.iter() {
            let file = dir(config, from).join(format!("{sound}.wav"));
            if file.is_file() {
                std::fs::copy(&file, to.join(format!("{sound}.wav"))).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}
pub fn delete(config: &Path, name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("That pack cannot be deleted".into());
    }
    // only the sounds a pack holds, then the folder if nothing else is in it
    let at = dir(config, name);
    for (_, sound, _) in ALL.iter() {
        let _ = std::fs::remove_file(at.join(format!("{sound}.wav")));
    }
    std::fs::remove_dir(&at).map_err(|e| format!("The pack's folder holds other files, so it was left: {e}"))?;
    let mut c = Choices::load(config);
    if c.pack == name {
        c.pack.clear();
        c.save(config)?;
    }
    Ok(())
}
/// A RIFF/WAVE file with a format and a data chunk, of a sensible size.
pub fn check_wav(b: &[u8]) -> Result<(), String> {
    let bad = || "That is not a WAV sound".to_string();
    if b.len() > MAX_SOUND {
        return Err(format!("A sound may be at most {} MB (a few seconds)", MAX_SOUND >> 20));
    }
    if b.len() < 44 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad());
    }
    let (mut at, mut format, mut data) = (12, false, false);
    while at + 8 <= b.len() {
        let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        format |= &b[at..at + 4] == b"fmt " && size >= 16;
        data |= &b[at..at + 4] == b"data" && size > 0;
        at = at.saturating_add(8 + size + (size & 1));
    }
    if format && data { Ok(()) } else { Err(bad()) }
}
fn sound_path(config: &Path, pack: &str, sfx: Sfx) -> Result<PathBuf, String> {
    if !valid_name(pack) {
        return Err("The built-in sounds stay as they are: make a pack of your own first".into());
    }
    Ok(dir(config, pack).join(format!("{}.wav", sfx.name())))
}
/// Put these WAV bytes in place of a sound.
pub fn replace(config: &Path, pack: &str, sfx: Sfx, wav: &[u8]) -> Result<(), String> {
    check_wav(wav)?;
    let to = sound_path(config, pack, sfx)?;
    std::fs::create_dir_all(dir(config, pack)).map_err(|e| e.to_string())?;
    std::fs::write(to, wav).map_err(|e| e.to_string())
}
/// Put a sound file in place of a sound; other formats are converted with ffmpeg (the first five seconds).
pub fn replace_from(config: &Path, pack: &str, sfx: Sfx, file: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if !meta.is_file() || meta.len() > 200 << 20 {
        return Err("Choose a sound file".into());
    }
    let wav = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if wav && meta.len() as usize <= MAX_SOUND {
        return replace(config, pack, sfx, &std::fs::read(file).map_err(|e| e.to_string())?);
    }
    sound_path(config, pack, sfx)?;
    let tmp = std::env::temp_dir().join(format!("nacre-sound-{}-{}.wav", std::process::id(), sfx.name()));
    let status = std::process::Command::new("ffmpeg").args(["-nostdin", "-v", "error", "-y", "-i"]).arg(file).args(["-t", "5", "-vn", "-ac", "2", "-ar", "48000", "-c:a", "pcm_s16le"]).arg(&tmp).stdin(std::process::Stdio::null()).status().map_err(|e| format!("Converting needs ffmpeg: {e}"))?;
    let result = if status.success() { std::fs::read(&tmp).map_err(|e| e.to_string()).and_then(|b| replace(config, pack, sfx, &b)) } else { Err("That file could not be read as sound".into()) };
    let _ = std::fs::remove_file(tmp);
    result
}
pub fn reset(config: &Path, pack: &str, sfx: Sfx) -> Result<(), String> {
    match std::fs::remove_file(sound_path(config, pack, sfx)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}
/// Does the pack replace this sound?
pub fn replaces(config: &Path, pack: &str, sfx: Sfx) -> bool {
    sound_path(config, pack, sfx).is_ok_and(|p| p.is_file())
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    name: String,
    /// (sound, length in bytes), in the order the bytes follow.
    sounds: Vec<(String, usize)>,
}
/// One file holding a whole pack.
pub fn export(config: &Path, pack: &str, to: &Path) -> Result<usize, String> {
    if !valid_name(pack) {
        return Err("Choose one of your own packs to export".into());
    }
    let mut sounds = vec![];
    let mut body = vec![];
    for (_, sound, _) in ALL.iter() {
        if let Ok(b) = std::fs::read(dir(config, pack).join(format!("{sound}.wav"))) {
            check_wav(&b).map_err(|e| format!("{sound}: {e}"))?;
            sounds.push((sound.to_string(), b.len()));
            body.extend(b);
        }
    }
    if sounds.is_empty() {
        return Err("This pack has no sounds of its own yet".into());
    }
    if body.len() > MAX_PACK {
        return Err(format!("The pack is over {} MB", MAX_PACK >> 20));
    }
    let count = sounds.len();
    let mut out = MAGIC.to_vec();
    out.extend(serde_json::to_vec(&Manifest { name: pack.into(), sounds }).map_err(|e| e.to_string())?);
    out.push(b'\n');
    out.extend(body);
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    std::fs::write(to, out).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(count)
}
/// Bring a pack in from a file; returns the name it got. Nothing is written unless all of it is right.
pub fn import(config: &Path, from: &Path) -> Result<String, String> {
    let bad = || "That is not a Nacre sound pack".to_string();
    let meta = std::fs::metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    if !meta.is_file() || meta.len() as usize > MAX_PACK + (64 << 10) {
        return Err(bad());
    }
    let bytes = std::fs::read(from).map_err(|e| e.to_string())?;
    let rest = bytes.strip_prefix(MAGIC).ok_or_else(bad)?;
    let end = rest.iter().position(|&b| b == b'\n').ok_or_else(bad)?;
    let m: Manifest = serde_json::from_slice(&rest[..end]).map_err(|_| bad())?;
    let mut body = &rest[end + 1..];
    let mut parts = vec![];
    for (sound, len) in &m.sounds {
        // only the sounds Nacre has, so a pack cannot name files elsewhere
        let (sfx, ..) = ALL.iter().find(|a| a.1 == sound).ok_or_else(bad)?;
        if *len > body.len() {
            return Err(bad());
        }
        let (part, tail) = body.split_at(*len);
        check_wav(part)?;
        parts.push((*sfx, part));
        body = tail;
    }
    if parts.is_empty() || !body.is_empty() {
        return Err(bad());
    }
    let base: String = m.name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(36).collect();
    let base = if valid_name(base.trim()) { base.trim().to_string() } else { "Imported".into() };
    let name = std::iter::once(base.clone()).chain((2..100).map(|n| format!("{base} {n}"))).find(|n| !dir(config, n).exists()).ok_or("Too many packs with that name")?;
    for (sfx, part) in parts {
        replace(config, &name, sfx, part)?;
    }
    Ok(name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    Noise,
}
pub const WAVES: [(Wave, &str); 4] = [(Wave::Sine, "Smooth"), (Wave::Triangle, "Soft"), (Wave::Square, "Buzzy"), (Wave::Noise, "Air")];

/// A small synthesiser: a tone that glides from one pitch to another, with an overtone and a gentle start and end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Synth {
    pub wave: Wave,
    /// Hertz at the start and the end.
    pub from: f32,
    pub to: f32,
    /// Seconds.
    pub length: f32,
    /// 0..1: how quickly it fades after starting.
    pub decay: f32,
    /// 0..1: a second voice a fifth higher.
    pub shimmer: f32,
    /// 0..1
    pub loudness: f32,
}
impl Default for Synth {
    fn default() -> Synth {
        Synth { wave: Wave::Sine, from: 520.0, to: 880.0, length: 0.18, decay: 0.5, shimmer: 0.25, loudness: 0.6 }
    }
}
impl Synth {
    /// A 16-bit mono WAV file.
    pub fn render(&self) -> Vec<u8> {
        const RATE: u32 = 48_000;
        let length = self.length.clamp(0.02, 2.0);
        let n = (length * RATE as f32) as usize;
        let (from, to) = (self.from.clamp(60.0, 6000.0), self.to.clamp(60.0, 6000.0));
        let (mut phase, mut high) = (0.0f32, 0.0f32);
        let mut seed = 0x2545_f491u32;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / n as f32;
            // pitches glide evenly to the ear
            let hz = from * (to / from).powf(t);
            phase = (phase + hz / RATE as f32).fract();
            high = (high + hz * 1.5 / RATE as f32).fract();
            let shape = |p: f32, noise: &mut u32| match self.wave {
                Wave::Sine => (p * std::f32::consts::TAU).sin(),
                Wave::Triangle => 4.0 * (p - 0.5).abs() - 1.0,
                // softened: a hard square hurts
                Wave::Square => ((p * std::f32::consts::TAU).sin() * 4.0).tanh() * 0.7,
                Wave::Noise => {
                    *noise ^= *noise << 13;
                    *noise ^= *noise >> 17;
                    *noise ^= *noise << 5;
                    // noise that follows the pitch a little
                    (*noise as f32 / u32::MAX as f32 * 2.0 - 1.0) * (0.55 + 0.45 * (p * std::f32::consts::TAU).sin())
                }
            };
            let a = shape(phase, &mut seed);
            let b = shape(high, &mut seed);
            let mix = (a + b * 0.5 * self.shimmer.clamp(0.0, 1.0)) / (1.0 + 0.5 * self.shimmer.clamp(0.0, 1.0));
            // 4 ms in, then fading; the last part always reaches silence, so nothing clicks
            let attack = (i as f32 / (0.004 * RATE as f32)).min(1.0);
            let release = ((n - i) as f32 / (0.012 * RATE as f32)).min(1.0);
            let fade = (-t * self.decay.clamp(0.0, 1.0) * 7.0).exp();
            samples.push((mix * attack * release * fade * self.loudness.clamp(0.0, 1.0) * 30000.0) as i16);
        }
        wav(RATE, &samples)
    }
}
fn wav(rate: u32, samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), rate.to_le_bytes().to_vec(), (rate * 2).to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
        out.extend(v);
    }
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nacre-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn the_synthesiser_makes_clean_sounds() {
        for (wave, _) in WAVES {
            let b = Synth { wave, ..Default::default() }.render();
            assert!(check_wav(&b).is_ok(), "{wave:?}");
            let s: Vec<i16> = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            assert_eq!(s.len(), (0.18 * 48000.0) as usize);
            assert!(s[0].abs() < 200 && s[s.len() - 1].abs() < 200, "{wave:?} starts and ends in silence");
            assert!(s.iter().map(|x| x.unsigned_abs()).max().unwrap() > 3000, "{wave:?} is heard");
        }
        let quiet = Synth { loudness: 0.0, ..Default::default() }.render();
        assert!(quiet[44..].iter().all(|&b| b == 0));
        assert!(Synth { length: 99.0, from: -1.0, to: 1e9, ..Default::default() }.render().len() <= 44 + 2 * 2 * 48000);
        assert!(check_wav(b"RIFF....WAVE").is_err() && check_wav(&[0; 100]).is_err());
        assert!(ALL.iter().all(|a| check_wav(a.2).is_ok()), "the built-in sounds pass the same check");
    }
    #[test]
    fn packs_are_made_changed_exported_and_imported() {
        let (a, b) = (folder("a"), folder("b"));
        assert!(create(&a, "Nacre", "").is_err() && create(&a, "../x", "").is_err() && create(&a, " x", "").is_err());
        create(&a, "My pack", "").unwrap();
        assert!(create(&a, "My pack", "").is_err());
        let beep = Synth::default().render();
        replace(&a, "My pack", Sfx::Notify, &beep).unwrap();
        assert!(replace(&a, "My pack", Sfx::Tap, b"nonsense").is_err());
        assert!(replace(&a, "", Sfx::Tap, &beep).is_err(), "the built-in pack stays");
        let other = a.join("other.wav");
        std::fs::write(&other, Synth { from: 200.0, ..Default::default() }.render()).unwrap();
        replace_from(&a, "My pack", Sfx::Error, &other).unwrap();
        assert!(replaces(&a, "My pack", Sfx::Error) && !replaces(&a, "My pack", Sfx::Tap));
        create(&a, "Copy", "My pack").unwrap();
        assert!(replaces(&a, "Copy", Sfx::Notify) && list(&a) == ["Copy", "My pack"]);
        let file = a.join("mine.nacresounds");
        assert_eq!(export(&a, "My pack", &file).unwrap(), 2);
        assert!(export(&a, "My pack", &file).is_err(), "never over an existing file");
        assert_eq!(import(&b, &file).unwrap(), "My pack");
        assert_eq!(import(&b, &file).unwrap(), "My pack 2");
        assert_eq!(std::fs::read(dir(&b, "My pack").join("notify.wav")).unwrap(), beep);
        // damaged or hostile files bring nothing in
        let good = std::fs::read(&file).unwrap();
        let broken = b.join("broken");
        for bytes in [good[..good.len() - 7].to_vec(), [good.clone(), vec![1, 2, 3]].concat(), b"NACRESOUNDS1\n{\"name\":\"x\",\"sounds\":[[\"../../evil\",4]]}\nabcd".to_vec(), b"PK\x03\x04".to_vec()] {
            std::fs::write(&broken, bytes).unwrap();
            assert!(import(&b, &broken).is_err());
        }
        assert_eq!(list(&b), ["My pack", "My pack 2"]);
        Choices { pack: "Copy".into(), muted: ["tap".to_string()].into() }.save(&a).unwrap();
        delete(&a, "Copy").unwrap();
        let c = Choices::load(&a);
        assert!(c.pack.is_empty() && c.muted.contains("tap") && list(&a) == ["My pack"]);
        reset(&a, "My pack", Sfx::Notify).unwrap();
        reset(&a, "My pack", Sfx::Notify).unwrap();
        assert!(!replaces(&a, "My pack", Sfx::Notify));
        std::fs::remove_dir_all(a).unwrap();
        std::fs::remove_dir_all(b).unwrap();
    }
}
