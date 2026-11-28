//! Following players and the sound while the widgets that show them are visible.
use super::*;
use std::time::{Duration, Instant};

impl Desktop {
    /// Play/pause, next, previous (widget buttons and the keyboard's media keys).
    pub fn media_command(&mut self, cmd: media::Cmd) {
        if self.media.is_none() && self.media_enabled {
            self.media = media::Media::start(None).ok();
        }
        if let Some(m) = &self.media {
            m.send(cmd);
        }
    }
    /// After each frame: start or stop following what the visible widgets need.
    pub(super) fn tick_media(&mut self) {
        let (player, sound) = self.media_wanted;
        let sound = sound && !self.locked;
        if player && self.media.is_none() && self.media_enabled {
            self.media = media::Media::start(None).ok();
        }
        if let Some(m) = self.media.as_mut() {
            m.watch(player);
        }
        if sound {
            self.audio_used = Instant::now();
            if self.audio.is_none() && self.media_enabled && Instant::now() >= self.audio_retry {
                self.audio = media::Audio::start().ok();
                self.audio_retry = Instant::now() + Duration::from_secs(5);
            }
        } else if self.audio.is_some() && self.audio_used.elapsed() >= Duration::from_millis(1500) {
            // nobody is looking: stop listening
            self.audio = None;
            self.levels = Default::default();
        }
        if self.audio.as_ref().is_some_and(media::Audio::ended) {
            self.audio = None;
            self.audio_retry = Instant::now() + Duration::from_secs(5);
        }
    }
    /// Anything new to draw: another song, or the sound moved (at most thirty times a second; silence is still).
    pub(super) fn poll_media(&mut self) -> bool {
        let mut changed = false;
        if let Some(m) = &self.media {
            let now = m.player();
            if now != self.player {
                self.player = now;
                changed = true;
            }
        }
        if let Some(a) = &self.audio {
            if self.media_wanted.1 && self.media_redrawn.elapsed() >= Duration::from_millis(33) {
                let l = a.levels();
                let still = |l: &media::Levels| l.loud < 0.0015 && l.bands.iter().all(|b| *b < 0.01);
                if l.serial != self.levels.serial && !(still(&l) && still(&self.levels)) {
                    self.levels = l;
                    self.media_redrawn = Instant::now();
                    changed = true;
                }
            }
        }
        changed
    }
}
