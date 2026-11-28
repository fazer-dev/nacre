# Nacre

*(formerly "Glass Desktop"; programs are still named `glass-*`)*
Build: `cargo build --release`
Run windowed nested session (needs a Wayland/X11 display): `./target/release/glass-shell`  (F1 launcher, F12 screenshot)
Tests: `cargo test --release`
Evidence run: `./target/release/glass-shell headless artifacts/releases/<UTC>-<name>`
Settings: `~/.config/glass-desktop/settings.json` (override with `GLASS_CONFIG_DIR`).

## Run as a nested desktop (Wayland clients connect to it)
`./target/release/glass-session` opens the Glass desktop in a window on your current desktop and prints `WAYLAND_DISPLAY=glass-wayland-N`.
Open the launcher (F1) to start installed applications, or run any Wayland app yourself: `WAYLAND_DISPLAY=glass-wayland-0 kitty`.
Headless (tests): `glass-session --headless --seconds 10 --screenshot out.png --spawn kitty`.
Keys: F1 launcher, F2 dock, F3/Alt+Tab switch window, Ctrl+W close, Alt+arrows move, Alt+Shift+arrows resize, F12 screenshot.
Install into your user prefix: `tools/install.sh` (undo: `tools/install.sh --uninstall`). Settings problems: `glass-session --reset-settings`.
**Not available yet:** choosing Glass at your login screen (the standalone DRM session is not implemented; see docs/ACCEPTANCE.md 13c).
Docs: docs/UX.md, docs/ARCHITECTURE.md, docs/SUPERVISOR.md, docs/DEPENDENCIES.md.

## What changed in the latest round
- `glass-shell` now starts the real session (same as `glass-session`): your installed apps appear in the launcher (F1) and run inside Glass windows.
- Window buttons: minimize (parks the window in the dock), maximize/restore, close. Double-click a title bar to maximize. Alt+F9 / Alt+F10 do the same from the keyboard.
- F4 (or click the status icons top-right): Quick Settings - Wi-Fi, Bluetooth, volume, brightness, do-not-disturb, Lock, Power. Settings has Network, Sound, Bluetooth and Power pages.
- Files is a separate application (`glass-files`, with its own desktop entry). It is pinned in the dock when installed (`tools/install.sh`, or automatically when run from this source tree).
- Photos and Image Viewer (`glass-photos`), default apps (VLC for video and audio, the browser for PDF), "Open with" in Files: docs/APPS.md.
- GPU: see docs/GPU.md. If `glass-session` prints `renderer: CPU fallback`, read the hint it prints (an NVIDIA driver/library mismatch is fixed by rebooting).
