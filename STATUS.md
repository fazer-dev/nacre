# Status

## Round 28 (2026-11-27 afternoon) — in progress
The owner was running the old ~/.local copy (apps "missing"); the current build is now installed (tools/install.sh).
Reported, to do: (1) Files: double-click and dragging files do not work; (2) mouse back/forward buttons;
(3) sticky notes should live on the desktop and be managed by the widget system; (4) Calendar: local only, remove Google
sync. After each: targeted tests, reinstall at the end.
DONE (1): in-window drag and double-click already worked on the current build; added drag between windows/applications.
DONE (2): mouse side buttons across the desktop and apps (docs/UX.md).
DONE (3): sticky notes are widgets (gallery, grid, widget editor and menus).
DONE (4): Calendar is local only; Google sign-in and sync removed (the Google setup notes below no longer apply).

## Current (2026-11-27)
All requests from the last two sessions are implemented: widget menus and free resize; sticky notes; Markdown reader and
Markdown Editor; code editor; calendar with Google sync; drop-down/animation-pack fix; Files "Sort by", Trash
confirmation and Properties; Settings → Graphics; installer graphics step and safe-graphics boot entry; long-uptime
fixes. Evidence: artifacts/releases/20261127T142835Z-27-notes-editor-calendar/.
Verification: full run 294 passed / 1 failed / 7 ignored; the failure (screen-sharing pill invisible) is fixed and its
tests pass; install and recovery scripts pass.

Needs the owner:
- `bash tools/install.sh` — the copy in ~/.local is from 2026-11-26 21:24 and lacks all of the above.
- ISO rebuild (administrator): `sudo tools/iso/build-iso.sh --out "$PWD/build/iso/next" --owner "$(id -u):$(id -g)"`,
  then boot it in a VM (add `--serial` for tools/iso/vmtest.py). Not done for these changes.
- Google Calendar: create your own OAuth client (docs/CALENDAR.md); never tried with a real account.
Untested: physical-display login for the new features; real install with the graphics/gaming choices; AMD/Intel/hybrid
hardware; THE FINALS. Known: CJK text draws as boxes.
Testing: targeted tests; full run only at the end of a round.

---
(Older notes below; the first block dates from 2026-11-23.)

# Status (2026-11-23, after the "window manager / services / GPU / Files" round)
Everything below has tests and inspected evidence in artifacts/releases/ (latest: *-14-wm-services; index: artifacts/INDEX.md).

DONE: window minimize/maximize/restore + dock parking; core services (Wi-Fi, sound, Bluetooth, battery/brightness, power) with Quick Settings and Settings pages; installed apps in the launcher and pinned apps in the dock; Files as a separate package (glass-files); GPU compositor + new glass shader and options (verified on a software GPU); `glass-shell` starts the real session.

BLOCKED / needs you:
1. REBOOT. Running kernel 7.2.11 with nvidia module 615.78 but linux 7.3.5 / nvidia 620.73 are installed, so no program can use the RTX 3060 yet. After rebooting run `./target/release/glass-session`: it should print `renderer: GPU NVIDIA ...`. Real GPU speed is unmeasured.
2. 13c standalone login session (DRM/KMS): still not built/tested (cannot be tried safely inside your running GNOME session).
3. Real-world service behaviour: services are tested against a fake machine; the real backends were only probed read-only. Lock/Power buttons act on your real session when you use them (Power needs two clicks).

KNOWN GAPS: no HiDPI scaling; no screen reader; popups/clipboard for hosted apps; GPU path re-uploads layers every animating frame (no cache yet); supervisor untested against the real service; project licence not chosen.

Resume: `cd ~/Projects/glass-desktop && cat STATUS.md docs/GPU.md && cargo build --release && cargo test --release`
Next suggested: after the reboot, measure the GPU path and cache unchanged layers; then HiDPI scale factor; then DRM session with a spare VT.
Model/budget: this session started on Opus 5.5 (could not self-switch), later Sonnet 5.5; no teammates; no usage/quota info was ever reported.

## Round 15 (taskbar, Settings, fluid glass)
- Done: unified taskbar (4 positions, 12/24h clock), categorised macOS-style Settings with scrolling, new glass controls/presets, GPU layer transforms for icon-anchored open/close morph. Evidence: artifacts/releases/20261123T123004Z-15-taskbar-settings-glass.
- Next: login-session backend (13c), HiDPI scaling, screen reader, clipboard/popups for hosted apps, GPU layer caching.

## Round 16 (themes, wallpaper, pin/unpin, snap, browser, frame)
- Done: Light/Dark/Auto with 4+4 palettes, Silk wallpaper, taskbar/launcher pin-unpin, snap layout flyout, default browser for all session links (xdg-open shim), rounded keyed glass surface for hosted apps with frame settings, solid (glass-off) styling. Evidence: artifacts/releases/20261123T130056Z-16-themes-snap-pin-browser.
- Next: login-session backend (13c), HiDPI, screen reader, clipboard/popups for hosted apps, link opening via D-Bus/portals, GPU layer caching.

## Round 17 (polish + Mac/Windows conveniences)
- Done: clipping/alignment fixes (rounded clip stack, ellipsis, taskbar end), Alt+Tab switcher, Super shortcuts, edge/corner snapping with preview and drag-to-unmaximize, calendar + notification centre, volume/brightness pop-ups and media keys, tooltips, battery alert, desktop/title/taskbar menus, calculator and URL results in the launcher, Quick Settings dark switch, Mac/Windows window buttons, auto-hide taskbar. Evidence: artifacts/releases/20261123T144004Z-17-polish-mac-win-features.
- Next: login-session backend (13c), HiDPI, screen reader, clipboard/popups for hosted apps, virtual desktops, GPU layer caching.

## Round 18 (session, X11, fullscreen, compatibility)
- Done: KMS session backend + session entry/installer (system step is the user's), Xwayland, popups/subsurfaces/clipboard/cursors/decoration, fullscreen + borderless + direct path, pointer lock/relative pointer/idle inhibit, game mode, theme icons, terminal apps, desktop actions, docs/FEATURES.md matrix. Evidence: artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen.
- Next: run the KMS session on a real console (needs the user), linux-dmabuf + direct scanout (games/Blender GL on Wayland), X11 clipboard bridge, DnD between real apps, lock screen, multi-monitor, HiDPI, virtual desktops.

## Round 19 (clean look, ISO builder, radii, title bar, displays + UI scale)
- Done: clean defaults + Density, glass-iso-builder app, radius settings, Firefox geometry crop, title bar height setting, Displays settings page, automatic/manual UI scale (HiDPI buffer scale, logical layout, pointer mapping, KMS mode switching). Evidence: artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/display-scale.
- Open: KMS session + mode switching untested on real hardware; VM install test not re-run after the seatd fix; Firefox shows duplicate window controls (hide Glass bar for client-decorated apps); multi-monitor; wp-fractional-scale.
- Round 19b: widget system (docs/WIDGETS.md) with 4 built-in widgets, edit mode and Settings page; XDG autostart. Evidence: .../display-scale and .../widgets in the round-18 release dir.
- Round 19c: client-side decorations (Firefox now has one title bar), virtual desktops + overview. Open: VM install re-test, multi-monitor, lock screen, per-desktop wallpaper, edge-specific CSD resize, dragging windows between desktops in the overview.
- Round 20: lock screen (PAM), Users & Accounts + Login & Security pages, Glass login screen for greetd + kiosk session, docs/LOGIN.md. Open: try the lock screen once on a real session with a second console open; greetd on real hardware; lock-session signal; DPMS blanking; notifications from apps, tray icons, polkit agent, screen sharing, keyboard/mouse settings (see the usability list).
- Round 21 (this session, after the lock screen): Settings search; taskbar styles (Glass/Windows/macOS/GNOME/Ubuntu) with floating/length/alignment/fit; colour tint + tinted icons; solid-mode palettes; ChatGPT-generated wallpaper pack (16); macOS-style lock screen + Lock Screen settings (grace, warning, lock before sleep); notifications from other apps; keyboard + mouse/touchpad settings (live); SDDM Glass theme + installer integration; polkit agent; Bluetooth details + controller tester; IME protocol globals. NOT done: screen sharing, IME candidate popup, pairing UI. Untested on real hardware: KMS/libinput settings, polkit with real polkitd, greetd, SDDM install from the ISO, IME engines.
- Round 22: wallpaper library (52 ChatGPT designs, Real-ESRGAN 4K, smart auto-crop, cropper, own pictures, animated wallpapers; docs/WALLPAPERS.md); fonts (system picker, font themes, Google Fonts download; docs/FONTS.md); **screen sharing** (xdg-desktop-portal ScreenCast backend over PipeWire, question + Stop pill; docs/SCREEN_SHARING.md). Open: screen sharing with a real browser/OBS in a live KMS session, per-window sharing, wlr-screencopy; per-monitor wallpapers; font choice for hosted apps; the items listed under Round 21.
- Round 23: VM fixes (installer frame/scaling/real transparency, display resize, hardware cursor, ~59 fps in the VM, no idle redraw, polkit registration). Round 24: Settings tree rebuilt as a page registry (docs/SETTINGS.md), drop-downs (settings + installer), icon styles, animation packs, window decoration sizes, taskbar window previews, Task Manager (docs/TASK_MANAGER.md), Glass logo, smoother wallpapers, GPU clip fix, faster frames (15.9 -> 9.9 ms scene benchmark on this machine). Open: full install from the ISO untested; real hardware untested; direct GPU scanout.

- Round 25: Default Apps page, "Open with" in Files, Photos + Image Viewer (`glass-photos`), VLC for video/audio, browser for PDF, GPU reading in the taskbar (docs/APPS.md); VLC and Firefox added to the ISO and installed-system package lists. Full test run and install scripts pass. Open: ISO not yet rebuilt with these changes (needs sudo), so VLC/Firefox opening files is untested inside Glass OS.
- Round 26 (started): Task Manager GPU (taskbar reading removed), GLES/dmabuf/scanout pipeline, multi-monitor, full Files manager + Trash + archives, FileManager1 for Firefox, system tray (SNI/dbusmenu/XEmbed), Bluetooth tools, graphics/NVIDIA settings, installer graphics setup, stability. Plan order: Task Manager -> GPU pipeline -> multi-monitor -> Files -> tray -> Bluetooth -> graphics -> installer -> stability.
