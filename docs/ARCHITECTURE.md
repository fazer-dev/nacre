# Architecture (living document)

## Machine inspection (2026-11-22)
- Arch Linux, kernel 7.2.11, 20 cores, 31 GiB RAM.
- Host session: GNOME/Mutter on Wayland (`wayland-0`, Xwayland `:1`). Must not be modified.
- GPU: NVIDIA RTX 3060, but `nvidia-smi` reports a driver/library version mismatch
  (userspace 620.73 vs loaded module) -> GPU paths are unreliable until the host reboots.
  Decision: **CPU rendering first**; GPU backend is a later, optional objective.
- Toolchain: rustc/cargo 1.100, gcc/clang, meson, cmake, python 3.14, node, go.
- Libraries present: wayland-server/client 1.26, wayland-protocols 1.50, xkbcommon, libinput,
  libdrm, gbm, EGL/GLES, Vulkan, SDL3, GTK4 4.24, pango, cairo, freetype, harfbuzz, fontconfig.
- Missing (not installed, host unchanged): wlroots, weston, cage, labwc, sway, Xephyr,
  libadwaita, gtk4-layer-shell.
- Capture: host is Mutter, which does not offer wlr-screencopy, so `grim` cannot capture it.
  Evidence is instead captured from the shell's own framebuffer (see below).

## Decisions
| # | Decision | Reason | Reversible |
|---|----------|--------|-----------|
| 1 | Language: Rust, Cargo workspace | Installed; safe; crates fetched to ~/.cargo only (no system packages) | yes |
| 2 | Stage 1 "nested session" = the shell runs as one window on the host Wayland (winit + softbuffer) and draws the whole desktop (wallpaper, windows, dock, launcher) itself | No compositor library is installed and installing system packages needs approval. Gives a real, runnable, nested desktop surface now | yes |
| 3 | Stage 2 (later): real Wayland compositor (smithay) hosting external clients, reusing `glass-ui` | Needed for third-party apps; larger effort, not part of milestone 1 | n/a |
| 4 | Shared UI library `glass-ui`: tokens, glass material, widgets, animation, text | Requirement: one native UI library | yes |
| 5 | Rasteriser: tiny-skia (CPU); text: fontdue; glass = downsampled box-blur of backdrop + tint + edge highlight | Deterministic, headless-capable, no GPU dependency | yes |
| 6 | Headless mode renders N frames to PNG and reports frame timings | Repeatable screenshots + measured performance | yes |
| 7 | Settings persisted as TOML-like JSON in `$XDG_CONFIG_HOME/glass-desktop/settings.json` (overridable by `GLASS_CONFIG_DIR`) | Preserves user settings; tests use a temp dir | yes |

## Limitation (honest)
Stage 1 apps are in-process modules of the shell, not separate Wayland clients. Screenshots are
framebuffer captures of the shell's own surface, not compositor screen captures.

## Crates (planned)
- `crates/glass-ui`   tokens, canvas, glass material, widgets, animation, settings store
- `crates/glass-shell` desktop shell binary (window manager, dock, launcher, apps)

## Dependencies / licenses
Recorded in docs/DEPENDENCIES.md after first lock file.

## Status as built (2026-11-23)
| Crate / tool | Role |
|---|---|
| glass-ui | tokens, CPU glass material (blur, refraction, chromatic aberration, rim light, adaptive WCAG legibility), widgets, springs, icons, settings (backup/recovery), WCAG helpers |
| glass-shell | desktop shell (windows, dock, launcher incl. installed apps, notifications, Settings, Notes, Files), scripted scenario harness, `glass-shell` single-window demo |
| glass-gpu | WGSL liquid-glass shader + wgpu pipeline; validated by naga and run on llvmpipe (Vulkan, GL); NOT yet used by the shell |
| glass-compositor | smithay Wayland compositor hosting external clients (wl_shm), `glass-session` (nested window / headless), in-repo test client |
| tools/ | install.sh (+tests), supervisor (+tests), recovery tests |
Decision 3 ("stage 2: real Wayland compositor") is realised for nested and headless use. Remaining architecture gaps: DRM/KMS + libseat backend for a login session (13c), GPU compositing in the shell, dmabuf clients, popups/clipboard, HiDPI.

## Update (2026-11-23, later)
| Crate | Role now |
|---|---|
| glass-gpu | wgpu compositor: wallpaper + layers, blur chain, liquid-glass shader (see docs/GPU.md); used by `glass-session` when a hardware GPU is available |
| glass-files | the Files application (separate binary + desktop entry; shares glass-ui) |
| glass-shell/services | Wi-Fi / sound / Bluetooth / power backends on a worker thread, with a fake backend for tests |
The shell draws into layers (recording `Canvas`); the CPU renderer remains the reference/fallback and renders the same scene.
