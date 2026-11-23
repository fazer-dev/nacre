# Glass Desktop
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
