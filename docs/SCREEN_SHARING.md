# Screen sharing

Glass is its own **xdg-desktop-portal ScreenCast backend**. Browsers (Firefox, Chromium: Meet, Zoom web, Discord, Teams), OBS and other apps that use the portal can share the whole screen.

## How it works
1. The app asks `org.freedesktop.portal.ScreenCast` (the portal frontend, package `xdg-desktop-portal`).
2. The frontend picks Glass as the backend (`share/xdg-desktop-portal/portals/glass.portal`, `glass-portals.conf`, `XDG_CURRENT_DESKTOP=Glass`) and calls `org.freedesktop.impl.portal.desktop.glass`, served by the Glass session itself.
3. Glass shows **"Share your screen?"** (Don't share / Share my screen; Esc refuses). Nothing is shared and no stream exists until you agree.
4. On approval Glass publishes the desktop as a **PipeWire video stream** (RGBx, the screen's size, up to 30 fps); the portal gives that stream only to the asking app.
5. While anyone watches, a **red pill "Sharing your screen with <app> · Stop"** stays on top of everything, and a notification says so. **Stop** ends every share at once and tells the portal (the app sees the stream end).

Frames are copied from the finished desktop picture only while someone watches (nothing is captured otherwise). The pointer is part of the picture.

## Needs
`pipewire`, `wireplumber`, `xdg-desktop-portal` (and a Wayland-capable app). The installer's package list has them. Set `GLASS_NO_SCREENCAST=1` to turn the backend off.

## Tested
- `crates/glass-shell/tests/screencast.rs`: the **real xdg-desktop-portal** on a private bus + Glass backend + a PipeWire consumer. CreateSession → SelectSources → Start (user asked once, allowed) → OpenPipeWireRemote → the consumer receives a frame whose left half is red and right half blue as pushed; Stop sharing ends the stream; a refusal is reported as cancelled and creates nothing.
- `scenario::focused::screen_sharing_question_indicator_and_stop`: the question owns input (shortcuts/typing inert), Share/Stop/Esc behave, the indicator names the app.

## Not done / limits
- **Whole screen only**: no per-window sharing, no screen choice for multiple monitors, no "remember my choice", no `persist_mode`.
- Not tested with a real browser or OBS on a running Glass session (needs the user's session); the portal path and PipeWire delivery are tested with the real frontend and a real PipeWire consumer.
- CPU frames are copied (no dmabuf zero-copy); 4K screens cost memory bandwidth at 30 fps. A screen resize during a share scales the picture to the promised size.
- No audio; no `wlr-screencopy`/`ext-image-copy-capture` Wayland protocols (apps that only speak those, like some wlroots recorders, cannot capture); the nested-window (winit) mode does not feed frames, only the real KMS session does.
