# Round 18: bootable session, X11 apps, fullscreen/games, real app compatibility

## Bootable session (login manager)
- `tools/glass-start` (session env, session bus, log + previous log) and `packaging/wayland-sessions/glass.desktop`; `tools/install.sh` installs both under your prefix.
- `tools/install-session.sh --system` registers the one file `glass.desktop` in `/usr/share/wayland-sessions` (refuses to overwrite foreign files, `--uninstall` removes only ours). **That is a privileged host change, so it is yours to run**: `sudo tools/install-session.sh --system --prefix ~/.local` after `tools/install.sh`.
- `glass-session --drm` runs on bare KMS: libseat (logind/seatd), libinput (tap-to-click, wheel, keys through xkb), vsynced page flips, VT switching (Ctrl+Alt+F1..F12), Ctrl+Alt+Backspace / desktop-menu Log out, software cursor (client cursors honoured), screenshots to ~/Pictures. `--probe` lists displays read-only (this machine: nvidia-drm, DP-1 3440x1440@60).
- **Not yet run on a real console**: it cannot be tested inside your running desktop (it refuses cleanly there, tested). Try from a TTY: `Ctrl+Alt+F3`, log in, `glass-start`; the log is `~/.local/state/glass-desktop/session.log`.

## Apps that are already installed on Linux
- **X11 apps via Xwayland** with a glass X window manager: windows, pixels, exact click translation, override-redirect menus, re-placement on move (Tk end-to-end test; `glxgears` runs, 4800 fps in software).
- Wayland apps: **popups** (menus/drop-downs, grab dismissal), **subsurfaces**, **clipboard + primary selection** (wl-copy/wl-paste round trip), wlr-data-control, xdg-decoration (apps drop their own title bars), xdg-activation, client cursors, middle/side buttons.
- Launcher: **real icons** from icon themes (freedesktop + KDE layout, PNG + SVG), `Terminal=true` apps run in your terminal emulator, desktop-entry **Actions** ("New Window") in right-click menus, D-Bus-activatable apps via `gio launch`. Apps are started with Wayland/Xwayland environment hints (Qt, GTK, Firefox, Electron, SDL).

## Fullscreen, games and pro apps
- xdg fullscreen, X11 fullscreen, F11 / Super+F, **borderless fullscreen detected automatically** (a buffer exactly the output size), no frame/taskbar/chrome while fullscreen.
- **Unredirected fast path**: a fullscreen window is presented straight from its pixels (CPU and GPU renderers). Compositor work per frame: 0.001 ms vs 32 ms for the composed desktop at 1280x800 (this excludes the final copy to the screen).
- **Pointer lock + relative pointer** (FPS games, Blender/CAD viewport rotation), raw device motion, **idle inhibit**, game mode: notifications held back (kept in the notification centre), background polling paused.
- Windows that resize themselves are followed instead of being cropped.

## Addendum: GPU-rendered Wayland apps (linux-dmabuf)
- linux-dmabuf (LINEAR, single-plane RGB) is advertised and read back by the compositor, so **Vulkan and EGL Wayland clients now run on the real GPU**: `vkcube --wsi wayland` renders on the RTX 3060 (tested end to end) and **Blender 5.3 starts on Wayland, goes fullscreen through the direct path and draws its GL viewport** (screenshots in e2e/). Screenshots now capture the fullscreen client's own pixels.

## Honest limits
- dmabuf frames are copied by the CPU each frame (linear only): fine for tools and moderate games, not yet zero-copy. Tiled modifiers, GPU import, direct scanout and adaptive sync/tearing are the remaining gaming work (docs/FEATURES.md 8.3, 8.8).
- X11 clipboard bridging, DnD between real apps, multi-monitor, HiDPI, lock screen are not done.

## Evidence
`e2e/` real client screenshots (popup + subsurface, X11 window and menu, theme icons, glxgears), `e2e-output.log` (41 PASS lines incl. the [PERF] line), `kms-probe.txt`, `gpu/`. Full `cargo test --release` passes (shell 20, compositor 16 incl. 14 end-to-end with real clients, GPU 6, UI 20), install/session/recovery scripts pass. See docs/FEATURES.md for the KDE/macOS/Windows matrix and what is queued.
