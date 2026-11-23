# Glass Desktop
Build: `cargo build --release`
Run windowed nested session (needs a Wayland/X11 display): `./target/release/glass-shell`  (F1 launcher, F12 screenshot)
Tests: `cargo test --release`
Evidence run: `./target/release/glass-shell headless artifacts/releases/<UTC>-<name>`
Settings: `~/.config/glass-desktop/settings.json` (override with `GLASS_CONFIG_DIR`).
