//! The screens, driven directly through the kernel's mode setting with plain ("dumb") buffers.
use drm::Device as _;
use drm::buffer::{Buffer, DrmFourcc};
use drm::control::{ClipRect, Device as _, Mode, ModeTypeFlags, connector, crtc, dumbbuffer::DumbBuffer, framebuffer};
use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};

struct Card(File);
impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}
impl drm::Device for Card {}
impl drm::control::Device for Card {}

pub struct Screen {
    connector: connector::Handle,
    crtc: crtc::Handle,
    mode: Mode,
    buffer: DumbBuffer,
    fb: framebuffer::Handle,
    pub size: (u32, u32),
}

pub struct Display {
    card: Card,
    pub screens: Vec<Screen>,
}

impl Display {
    /// The first graphics device with a screen attached.
    pub fn open() -> Result<Display, String> {
        let mut cards: Vec<_> = std::fs::read_dir("/dev/dri").map_err(|e| format!("/dev/dri: {e}"))?.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("card"))).collect();
        cards.sort();
        let mut why = "no graphics device".to_string();
        for p in cards {
            match std::fs::OpenOptions::new().read(true).write(true).open(&p).map_err(|e| e.to_string()).and_then(|f| Display::on(Card(f))) {
                Ok(d) => return Ok(d),
                Err(e) => why = format!("{}: {e}", p.display()),
            }
        }
        Err(why)
    }
    fn on(card: Card) -> Result<Display, String> {
        let _ = card.acquire_master_lock();
        let res = card.resource_handles().map_err(|e| e.to_string())?;
        let mut screens: Vec<Screen> = vec![];
        for &h in res.connectors() {
            let Ok(info) = card.get_connector(h, true) else { continue };
            if info.state() != connector::State::Connected {
                continue;
            }
            let Some(mode) = info.modes().iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).or_else(|| info.modes().first()).copied() else { continue };
            let free = |c: &crtc::Handle| !screens.iter().any(|s| s.crtc == *c);
            let mut choices: Vec<crtc::Handle> = info.current_encoder().and_then(|e| card.get_encoder(e).ok()).and_then(|e| e.crtc()).into_iter().collect();
            for &e in info.encoders() {
                if let Ok(enc) = card.get_encoder(e) {
                    choices.extend(res.filter_crtcs(enc.possible_crtcs()));
                }
            }
            let Some(crtc) = choices.into_iter().find(|c| free(c)) else { continue };
            let (w, ht) = (mode.size().0 as u32, mode.size().1 as u32);
            let Ok(buffer) = card.create_dumb_buffer((w, ht), DrmFourcc::Xrgb8888, 32) else { continue };
            let Ok(fb) = card.add_framebuffer(&buffer, 24, 32) else { continue };
            screens.push(Screen { connector: h, crtc, mode, buffer, fb, size: (w, ht) });
        }
        if screens.is_empty() {
            return Err("no screen is connected".into());
        }
        Ok(Display { card, screens })
    }
    /// Show a picture (premultiplied RGBA, as large as screen `i`).
    pub fn show(&mut self, i: usize, rgba: &[u8], first: bool) -> Result<(), String> {
        let s = &mut self.screens[i];
        let (w, h) = (s.size.0 as usize, s.size.1 as usize);
        let pitch = s.buffer.pitch() as usize;
        {
            let mut map = self.card.map_dumb_buffer(&mut s.buffer).map_err(|e| e.to_string())?;
            for (y, row) in rgba.chunks_exact(w * 4).take(h).enumerate() {
                for (dst, px) in map[y * pitch..y * pitch + w * 4].chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                    dst.copy_from_slice(&[px[2], px[1], px[0], 0]);
                }
            }
        }
        if first {
            self.card.set_crtc(s.crtc, Some(s.fb), (0, 0), &[s.connector], Some(s.mode)).map_err(|e| format!("set mode: {e}"))?;
        }
        // some drivers (virtual machines, USB screens) only show what they are told has changed
        let _ = self.card.dirty_framebuffer(s.fb, &[ClipRect::new(0, 0, w as u16, h as u16)]);
        Ok(())
    }
    /// Step aside so the text console can be seen, and come back (the next `show` with `first` restores).
    pub fn release(&mut self) {
        let _ = self.card.release_master_lock();
    }
    pub fn take(&mut self) {
        let _ = self.card.acquire_master_lock();
    }
}
