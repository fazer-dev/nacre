//! Sound packs: your own versions of the interface sounds, which of them are heard, making new ones with a small
//! synthesiser, and moving packs between computers as one file.
//!
//! Choices are in `sounds.json` in the settings folder; a pack is a folder `sound-packs/<name>/` holding `<sound>.wav`
//! for the sounds it replaces. Sounds a pack does not replace stay as they are.
use crate::sound::{ALL, Sfx};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
        let notes = dir(config, from).join(DESIGNS);
        if notes.is_file() {
            std::fs::copy(notes, to.join(DESIGNS)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
pub fn delete(config: &Path, name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("That pack cannot be deleted".into());
    }
    // only the sounds a pack holds (and the notes of their designs), then the folder if nothing else is in it
    let at = dir(config, name);
    for (_, sound, _) in ALL.iter() {
        let _ = std::fs::remove_file(at.join(format!("{sound}.wav")));
    }
    let _ = std::fs::remove_file(at.join(DESIGNS));
    std::fs::remove_dir(&at).map_err(|e| format!("The pack's folder holds other files, so it was left: {e}"))?;
    let mut c = Choices::load(config);
    if c.pack == name {
        c.pack.clear();
        c.save(config)?;
    }
    Ok(())
}
/// Give one of your packs another name.
pub fn rename(config: &Path, from: &str, to: &str) -> Result<(), String> {
    if !valid_name(from) || !valid_name(to) {
        return Err("Use letters, digits, spaces, - or _ for the name (not \"Nacre\")".into());
    }
    if from == to {
        return Ok(());
    }
    if dir(config, to).exists() {
        return Err("There is already a pack with that name".into());
    }
    std::fs::rename(dir(config, from), dir(config, to)).map_err(|e| format!("Could not rename: {e}"))?;
    let mut c = Choices::load(config);
    if c.pack == from {
        c.pack = to.into();
        c.save(config)?;
    }
    Ok(())
}

/// Where a pack notes how its designed sounds were made, so that they can be changed later.
const DESIGNS: &str = "designs.json";
pub fn designs(config: &Path, pack: &str) -> BTreeMap<String, Synth> {
    if !valid_name(pack) {
        return BTreeMap::new();
    }
    std::fs::read_to_string(dir(config, pack).join(DESIGNS)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}
/// Note (or forget) the design of one sound.
pub fn keep_design(config: &Path, pack: &str, sfx: Sfx, design: Option<Synth>) -> Result<(), String> {
    if !valid_name(pack) {
        return Ok(());
    }
    let mut all = designs(config, pack);
    match design {
        Some(d) => all.insert(sfx.name().to_string(), d),
        None => all.remove(sfx.name()),
    };
    let file = dir(config, pack).join(DESIGNS);
    if all.is_empty() {
        let _ = std::fs::remove_file(file);
        return Ok(());
    }
    std::fs::write(file, serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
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
    keep_design(config, pack, sfx, None)?;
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
    /// How the designed ones were made (older files have none).
    #[serde(default)]
    designs: BTreeMap<String, Synth>,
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
    out.extend(serde_json::to_vec(&Manifest { name: pack.into(), sounds, designs: designs(config, pack) }).map_err(|e| e.to_string())?);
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
        if let Some(d) = m.designs.get(sfx.name()) {
            keep_design(config, &name, sfx, Some(*d))?;
        }
    }
    Ok(name)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Wave {
    #[default]
    Sine,
    Triangle,
    Square,
    Noise,
    Saw,
    Bell,
}
pub const WAVES: [(Wave, &str); 6] = [(Wave::Sine, "Smooth"), (Wave::Triangle, "Soft"), (Wave::Square, "Buzzy"), (Wave::Noise, "Air"), (Wave::Saw, "Bright"), (Wave::Bell, "Bell")];

/// A small synthesiser: a tone that glides from one pitch to another, with an overtone, a wobble, breath, an echo and a
/// gentle start and end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    /// 0..1: how slowly it swells in (0: at once).
    pub attack: f32,
    /// 0..1: how much the pitch wobbles.
    pub wobble: f32,
    /// 0..1: noise mixed in.
    pub breath: f32,
    /// 0..1: how loudly it repeats.
    pub echo: f32,
}
impl Default for Synth {
    fn default() -> Synth {
        Synth { wave: Wave::Sine, from: 520.0, to: 880.0, length: 0.18, decay: 0.5, shimmer: 0.25, loudness: 0.6, attack: 0.0, wobble: 0.0, breath: 0.0, echo: 0.0 }
    }
}
/// Designs to start from.
pub const PRESETS: [&str; 5] = ["Click", "Pop", "Chime", "Whoosh", "Bubble"];
impl Synth {
    pub fn preset(i: usize) -> Synth {
        let base = Synth::default();
        match i {
            0 => Synth { wave: Wave::Triangle, from: 1900.0, to: 900.0, length: 0.04, decay: 0.8, shimmer: 0.0, ..base },
            1 => Synth { from: 300.0, to: 900.0, length: 0.09, decay: 0.55, shimmer: 0.1, ..base },
            2 => Synth { wave: Wave::Bell, from: 880.0, to: 880.0, length: 0.7, decay: 0.55, shimmer: 0.4, echo: 0.35, ..base },
            3 => Synth { wave: Wave::Noise, from: 300.0, to: 2200.0, length: 0.35, decay: 0.2, shimmer: 0.0, attack: 0.6, loudness: 0.45, ..base },
            _ => Synth { from: 240.0, to: 1200.0, length: 0.14, decay: 0.35, shimmer: 0.0, wobble: 0.25, attack: 0.15, ..base },
        }
    }
    /// A different usable design for every `seed`.
    pub fn random(seed: u64) -> Synth {
        let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 24) as u32 as f32 / u32::MAX as f32
        };
        let pitch = |v: f32| 160.0 * (14.0f32).powf(v);
        let often = |chance: f32, most: f32, next: &mut dyn FnMut() -> f32| if next() < chance { next() * most } else { 0.0 };
        let wave = WAVES[(next() * WAVES.len() as f32) as usize % WAVES.len()].0;
        let (from, to, length, decay) = (pitch(next()), pitch(next()), 0.04 + next() * next() * 0.7, 0.25 + next() * 0.7);
        Synth { wave, from, to, length, decay, shimmer: often(0.6, 0.8, &mut next), loudness: 0.6, attack: often(0.25, 0.5, &mut next), wobble: often(0.25, 0.6, &mut next), breath: often(0.2, 0.4, &mut next), echo: often(0.3, 0.6, &mut next) }
    }
    /// A 16-bit mono WAV file.
    pub fn render(&self) -> Vec<u8> {
        const RATE: u32 = 48_000;
        let length = self.length.clamp(0.02, 2.0);
        let n = (length * RATE as f32) as usize;
        let (from, to) = (self.from.clamp(60.0, 6000.0), self.to.clamp(60.0, 6000.0));
        let unit = |v: f32| v.clamp(0.0, 1.0);
        let (shimmer, wobble, breath, echo) = (unit(self.shimmer), unit(self.wobble), unit(self.breath), unit(self.echo));
        // 4 ms in at the quickest, up to the whole first two thirds
        let swell = (0.004 * RATE as f32).max(unit(self.attack) * n as f32 * 0.66);
        let (mut phase, mut high) = (0.0f32, 0.0f32);
        let mut seed = 0x2545_f491u32;
        let mut samples = Vec::with_capacity(n);
        let noise = |seed: &mut u32| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            *seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        for i in 0..n {
            let t = i as f32 / n as f32;
            // pitches glide evenly to the ear; a wobble of up to a semitone and a half, nine times a second
            let hz = from * (to / from).powf(t) * (1.0 + wobble * 0.09 * (i as f32 / RATE as f32 * 9.0 * std::f32::consts::TAU).sin());
            phase = (phase + hz / RATE as f32).fract();
            high = (high + hz * 1.5 / RATE as f32).fract();
            let shape = |p: f32, seed: &mut u32| {
                let turn = std::f32::consts::TAU * p;
                match self.wave {
                    Wave::Sine => turn.sin(),
                    Wave::Triangle => 4.0 * (p - 0.5).abs() - 1.0,
                    // softened: a hard square hurts
                    Wave::Square => (turn.sin() * 4.0).tanh() * 0.7,
                    // noise that follows the pitch a little
                    Wave::Noise => noise(seed) * (0.55 + 0.45 * turn.sin()),
                    // the first few steps of a saw, which keeps it from being harsh
                    Wave::Saw => (1..=5).map(|k| (turn * k as f32).sin() / k as f32).sum::<f32>() * 0.55,
                    // a struck bell: partials that are not whole multiples
                    Wave::Bell => (turn.sin() + 0.5 * (turn * 2.0).sin() * (1.0 - t) + 0.35 * (turn * 3.0).sin() * (1.0 - t) * (1.0 - t)) * 0.62,
                }
            };
            let a = shape(phase, &mut seed);
            let b = shape(high, &mut seed);
            let mut mix = (a + b * 0.5 * shimmer) / (1.0 + 0.5 * shimmer);
            if breath > 0.0 {
                mix = mix * (1.0 - breath * 0.7) + noise(&mut seed) * breath * 0.7;
            }
            // swelling in, then fading; the last part always reaches silence, so nothing clicks
            let attack = (i as f32 / swell).min(1.0);
            let release = ((n - i) as f32 / (0.012 * RATE as f32)).min(1.0);
            let fade = (-t * unit(self.decay) * 7.0).exp();
            samples.push((mix * attack * release * fade * unit(self.loudness) * 30000.0) as i16);
        }
        if echo > 0.0 {
            let gap = (0.11 * RATE as f32) as usize;
            let dry = samples.clone();
            samples.resize(n + gap * 3, 0);
            for k in 1..=3 {
                let level = (echo * 0.62).powi(k as i32);
                for (i, &s) in dry.iter().enumerate() {
                    let at = &mut samples[i + gap * k];
                    *at = at.saturating_add((s as f32 * level) as i16);
                }
            }
        }
        wav(RATE, 1, &samples)
    }
}

/// A sound's samples as 16-bit values, with its rate and channel count.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}
impl Clip {
    /// Read PCM (8, 16, 24 or 32 bits) or float WAV bytes.
    pub fn read(b: &[u8]) -> Result<Clip, String> {
        check_wav(b)?;
        let bad = || "This sound is in a form that cannot be edited; use \"From a file\" to convert it".to_string();
        let (mut at, mut format, mut data) = (12, None, None);
        while at + 8 <= b.len() {
            let size = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
            let body = &b[at + 8..(at + 8).saturating_add(size).min(b.len())];
            if &b[at..at + 4] == b"fmt " && body.len() >= 16 {
                let word = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                let kind = if word(0) == 0xfffe && body.len() >= 26 { word(24) } else { word(0) };
                format = Some((kind, word(2), u32::from_le_bytes([body[4], body[5], body[6], body[7]]), word(14)));
            } else if &b[at..at + 4] == b"data" {
                data = Some(body);
            }
            at = at.saturating_add(8 + size + (size & 1));
        }
        let (Some((kind, channels, rate, bits)), Some(data)) = (format, data) else { return Err(bad()) };
        if channels == 0 || channels > 8 || rate < 4000 || rate > 384_000 {
            return Err(bad());
        }
        let samples: Vec<i16> = match (kind, bits) {
            (1, 8) => data.iter().map(|&v| (i16::from(v) - 128) << 8).collect(),
            (1, 16) => data.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect(),
            (1, 24) => data.chunks_exact(3).map(|c| i16::from_le_bytes([c[1], c[2]])).collect(),
            (1, 32) => data.chunks_exact(4).map(|c| i16::from_le_bytes([c[2], c[3]])).collect(),
            (3, 32) => data.chunks_exact(4).map(|c| (f32::from_le_bytes([c[0], c[1], c[2], c[3]]).clamp(-1.0, 1.0) * 32767.0) as i16).collect(),
            _ => return Err(bad()),
        };
        Ok(Clip { rate, channels, samples })
    }
    pub fn write(&self) -> Vec<u8> {
        wav(self.rate, self.channels, &self.samples)
    }
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / f32::from(self.channels) / self.rate as f32
    }
    /// The loudest moment in each of `columns` equal parts, 0 to 1: the shape to draw.
    pub fn peaks(&self, columns: usize) -> Vec<f32> {
        let n = self.samples.len();
        (0..columns).map(|i| self.samples[i * n / columns.max(1)..(i + 1) * n / columns.max(1)].iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0).collect()
    }
    /// The sound cut, turned, sped up, made louder or quieter and faded as asked.
    pub fn shaped(&self, s: &Shape) -> Clip {
        let ch = usize::from(self.channels);
        let frames = self.samples.len() / ch;
        let first = (s.start.clamp(0.0, 0.98) * frames as f32) as usize;
        let last = ((s.end.clamp(0.0, 1.0) * frames as f32) as usize).clamp(first + 1, frames.max(first + 1));
        let speed = s.speed.clamp(0.25, 4.0);
        let n = (((last - first) as f32 / speed) as usize).max(1);
        let ramp = (self.rate as f32 * 0.004).max(1.0);
        let fade = s.fade.clamp(0.0, 1.0) * n as f32;
        let mut out = Vec::with_capacity(n * ch);
        for i in 0..n {
            let k = if s.reverse { n - 1 - i } else { i };
            let pos = first as f32 + k as f32 * speed;
            let (a, f) = (pos as usize, pos.fract());
            // no clicks at a cut edge
            let edge = (i as f32 / ramp).min(1.0) * ((n - i) as f32 / ramp).min(1.0);
            let out_fade = if fade > 1.0 { ((n - i) as f32 / fade).min(1.0) } else { 1.0 };
            for c in 0..ch {
                let at = |frame: usize| self.samples.get(frame.min(frames.saturating_sub(1)) * ch + c).map_or(0.0, |&v| f32::from(v));
                let v = at(a) * (1.0 - f) + at(a + 1) * f;
                out.push((v * edge * out_fade * s.volume.clamp(0.0, 3.0)).clamp(-32768.0, 32767.0) as i16);
            }
        }
        Clip { rate: self.rate, channels: self.channels, samples: out }
    }
}
/// Changes to a sound that is already there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Where it now starts and ends, as parts of the whole.
    pub start: f32,
    pub end: f32,
    /// 1: as it is.
    pub volume: f32,
    /// 0..1: how much of the end fades away.
    pub fade: f32,
    /// 1: as it is; higher is quicker and higher pitched.
    pub speed: f32,
    pub reverse: bool,
}
impl Default for Shape {
    fn default() -> Shape {
        Shape { start: 0.0, end: 1.0, volume: 1.0, fade: 0.0, speed: 1.0, reverse: false }
    }
}
fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), channels.to_le_bytes().to_vec(), rate.to_le_bytes().to_vec(), (rate * u32::from(channels) * 2).to_le_bytes().to_vec(), (channels * 2).to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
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
    #[test]
    fn designs_are_remembered_packs_renamed_and_sounds_reshaped() {
        let a = folder("c");
        create(&a, "One", "").unwrap();
        let d = Synth::preset(2);
        replace(&a, "One", Sfx::Notify, &d.render()).unwrap();
        keep_design(&a, "One", Sfx::Notify, Some(d)).unwrap();
        Choices { pack: "One".into(), ..Default::default() }.save(&a).unwrap();
        rename(&a, "One", "Two").unwrap();
        assert!(list(&a) == ["Two"] && Choices::load(&a).pack == "Two" && designs(&a, "Two")["notify"] == d);
        assert!(rename(&a, "Two", "../x").is_err() && rename(&a, "Two", "Nacre").is_err());
        let file = a.join("two.nacresounds");
        export(&a, "Two", &file).unwrap();
        let name = import(&a, &file).unwrap();
        assert_eq!(designs(&a, &name)["notify"], d);
        delete(&a, &name).unwrap();
        reset(&a, "Two", Sfx::Notify).unwrap();
        assert!(designs(&a, "Two").is_empty() && !dir(&a, "Two").join("designs.json").exists());
        // shaping: half as long at twice the speed, silent edges, backwards
        let clip = Clip::read(&Synth::default().render()).unwrap();
        assert_eq!(Clip::read(&clip.write()).unwrap(), clip);
        let half = clip.shaped(&Shape { speed: 2.0, ..Default::default() });
        assert!((half.seconds() - clip.seconds() / 2.0).abs() < 0.001);
        let cut = clip.shaped(&Shape { start: 0.25, end: 0.75, volume: 0.0, ..Default::default() });
        assert!(cut.samples.len() == clip.samples.len() / 2 && cut.samples.iter().all(|&s| s == 0));
        let back = clip.shaped(&Shape { reverse: true, ..Default::default() });
        assert!(back.samples[0] == 0 && back != clip);
        for i in 0..PRESETS.len() {
            assert!(check_wav(&Synth::preset(i).render()).is_ok());
        }
        for seed in 0..40 {
            let s = Synth::random(seed);
            let c = Clip::read(&s.render()).unwrap();
            assert!(c.seconds() < 2.5 && c.peaks(10).iter().any(|&p| p > 0.05), "{seed}: {s:?}");
        }
        std::fs::remove_dir_all(a).unwrap();
    }
}
