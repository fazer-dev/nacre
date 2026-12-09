# Status

## Round 29 (started 2026-11-27 night) — the owner's list; tick items as they are finished, committed and installed
- [x] Typing into desktop notes did not work in the nested window (the way the owner runs Glass)
- [x] Feedback app; the owner's command "Feedback MOTHERFUCKER" means: read it and fix the items one by one
- [x] Gaps for maximized and split windows (screen edges, taskbar, between windows)
- [x] Widgets stop drawing/updating when covered or behind maximized/fullscreen windows (stay if seen through glass)
- [x] Time-and-day clock widget, chosen font, with or without a card
- [x] Media controls widget and music visualizer widgets (several styles)
- [x] App and web-address shortcut widgets with choosable icons
- [x] More built-in icons for folders and apps, usable in Files
- [x] Screen blanking and laptop behaviour (tests only; no real laptop or DPMS check)
- [x] Keyboard shortcut settings (every system shortcut)
- [x] Language support (fallback fonts, shaping) and emoji picker; input-method engines untested
- [x] Updates manager in Settings (real update run untested)
- [x] Software app: installed packages, Arch repositories, AUR; Flatpak store (real install/remove untested)
- [x] Printers: settings page and print dialog with preview and the usual options (real printer untested)
Added while the round was running (owner):
- [x] Sound effects for interactions (bubbly, clean, satisfying), switchable (not yet judged by ear)
- [x] Sliders with a moving wavy line while adjusted (switchable); wavy electric window border for chosen apps only
- [x] A Glass version of the Anserin Claude panel: Claude Studio (own code; tested with a stand-in, not the real `claude`)
- Always update the installed local copy after changes
Then: full test run, evidence, install, report. **Done 2026-11-28.**

## Round 30 — the owner's next list (added 2026-11-28; after round 29's items). "The last big round: after it, maintenance."
Desktop
- [x] As many good-looking generated wallpapers as practical; one in the style of an OS release becomes the default
- [x] Taskbar fully under the user's control: Settings and Notes can be unpinned (and everything else arranged)
- [x] Spotlight search, very fast: apps, files and the other things macOS Spotlight finds
- [x] Sound Studio (opened only from Settings) with pack export and import; each sound can be switched off
- [x] More display settings: night light, remembered resolution and refresh rate with keep-or-revert
- [x] Spacing and overlap check on every screen (automatic check added; faults found were fixed)
- [x] A creative new name (Nacre) and an original logo (nautilus)
Installing and booting ("installation and boot menus WAY more clean")
- [x] ISO Creator (installed by default): apps, packages, AUR, package files, Flatpaks, install defaults, files
- [x] Live installer or flash writer; flashed computers set up at first start, then the login screen
- [x] Silent zero-delay start; holding Esc opens recovery (partition editor, password reset, erase, terminal, continue)
- [x] Mark with a small loading bar on loading screens and recovery
- [x] "hello" written stroke by stroke in 15 languages with the cycling hint
- [x] LUKS encryption choice in both installers
- [x] Firewall app (ufw); security packages installed and configured by the installer and first start
- [x] Hardware detected and drivers added by the installers
- [x] External drives: question on connect, notifications, standing choice, open, unmount, eject
- [x] Image carries current Arch packages, apps, custom packages and files; checked in virtual machines

## Round 32 (started 2026-11-28 11:45) — the Feedback app's open items (#1-#15); tick when verified, committed, installed
- [x] 1 Windows never go under a visible taskbar
- [x] 2 Resolution and refresh rate in Display settings (also where the owner runs it: nested)
- [x] 3 More built-in app icons; a better Accessibility icon
- [x] 4 Volume slider follows the pointer, no replaying of old positions
- [x] 5 Audio output and microphone choice in Quick Settings
- [x] 6 ISO Creator "copy settings" carries sound packs
- [x] 7 The same system sliders in every app
- [x] 8 More Sound Studio features (the owner's packs must be preserved)
- [x] 9 A file picker (portal) using Files, working with Firefox; used by Sound Studio too
- [x] 10 Clipboard with images and custom formats; a history app (10 entries)
- [x] 11 Arrow keys in Sound Studio path fields
- [x] 12 Notifications open their app or link; a close button with an animation
- [x] 13 More window-drag animations
- [x] 14 VLC: separate volume window and flashing windows
- [x] 15 Flathub icons, pictures and descriptions in Software
- [x] Added during the round (owner): Cloud Sync, a weekly Google Drive / folder sync (real Google Drive untested; real rclone checked on local folders)

## Round 37 (2026-11-29) — owner: installer and flash writer do not fit the monitor and are very laggy
- [x] Nacre's apps are whole and pixel for pixel at fractional scales (they were cropped and stretched); both renderers
- [x] Fullscreen installer drawn by the GPU straight to the screen; installer redraws only when needed
- [x] Without a usable GPU the live installer stays fullscreen
Code f38e79a. Compositor, installer and shell tests: 200 passed, 3 ignored. Built and installed. Measured headless on an
RTX 3060 only; no real display session, integrated graphics or VM. Images not rebuilt.
Evidence: artifacts/releases/20261130T002947Z-37-installer-scaling. **Done 2026-11-29.**
Correction 439966a: on the real display path the fullscreen installer was still wrong (two-thirds size in a corner at
150%). Fixed and tested by rendering what the display is given; installed. Images built before 439966a have the fault.
Next: the owner rebuilds the flash image and tries it on the Lenovo IdeaPad 3. If it lags, get
`grep -E "renderer|kms:" ~/.local/state/glass-desktop/session.log` there (Ctrl+Alt+F2, user `live`). Lag not reproduced.
Open: screenshots of a fullscreen app in the GPU display session may show the wallpaper (unverified).

## Round 36 (2026-11-29) — owner: the file picker everywhere a path is set; click to place the cursor in text boxes
- [x] File picker wherever a file or folder path is set (table in docs/FILES.md; buttons tested with a stand-in)
- [x] Text boxes place the cursor where clicked (shared `glass_ui::caret` / `field`)
- [x] Claude Code's prompt in Claude Studio takes clicks (checked against Claude Code 2.1.332, isolated)
Code 77ab149. Full serial run: 452 passed, 11 ignored. Built and installed. Not tried by hand in the installed
session; images not rebuilt. Evidence: artifacts/releases/20261129T211915Z-36-picker-and-cursor. **Done 2026-11-29.**
Next: nothing pending; the owner closes and reopens Nacre. Run full suites with `-- --test-threads=1`.

## Round 35 (2026-11-29) — owner: fonts, Remote Desktop, SSH, firewall and networking
- [x] Font settings for widgets (font, size, bold; all or each)
- [x] Any Google font as the system font (full catalogue; real downloads checked into a temporary folder)
- [x] SSH manager (tested with stand-ins; no real remote computer)
- [x] Remote Desktop manager (Sunshine, Moonlight, Tailscale; tested with stand-ins, not between real computers)
- [x] Firewall and network settings enhanced (tested with stand-ins; this computer's network and firewall untouched)
Full run at e5f4ddc: 431 passed, 11 ignored; the one failure was the sound test with sound switched off.
Images not rebuilt. **Done 2026-11-29.**

## Round 34 (2026-11-29) — owner: Nacre wallpaper and theme presets
- [x] The owner's picture upscaled to 5K with 14 colour versions, default (older installs switched once)
- [x] Settings > Appearance > Themes: 38 presets, restore of your own look, 12 accents (tested with simulated services)

## Round 33 (2026-11-28) — owner: self-improvement from inside the Claude app
- [x] Claude Studio "Improve Nacre" and Feedback "Fix with Claude": saves the build, runs Claude Code on the source,
      tests/commits/installs, restore a saved build (tested with a stand-in; no real session run)

## Round 31 (2026-11-28) — owner: a power menu in the status area; a black-and-white loading logo
- [x] Power button in the status area (not an app on the bar): lock, log out, sleep, hibernate, restart, firmware, shut down
- [x] Loading screens: the logo in plain white with nothing behind it (boot, recovery, install progress)

## Current (2026-11-28)
Round 32 (the Feedback list #1-#15 and Cloud Sync) is built, tested and installed to ~/.local; all fifteen items are
marked done in the Feedback app. Full run 408 passed, 11 ignored, 2 failures explained and passing since (see the round's
release notes, which also list what was not tested). Release images in build/iso/release/ include it (boot-checked to the installer).
The project is in maintenance.

Needs the owner:
- Reopen the Nacre window to run the new build.
- Cloud Sync: choose the sync and sign in to Google (rclone is not installed on this computer; the app offers it).
- Try an image on a real computer (turn Secure Boot off); nothing has run on physical hardware yet.

## Before that (2026-11-27, after round 28)
Done and installed to ~/.local: Files drag and drop between windows and applications; mouse back/forward buttons;
sticky notes as desktop widgets; local-only Calendar. Also in this build: widget menus and free resize, Markdown reader
and editor, code editor, Files sort/Trash confirmation/Properties, Settings → Graphics, installer graphics step,
long-uptime fixes. Evidence: the *-27-* and *-28-* directories under artifacts/releases/.
Verification: full run 295 passed, 0 failed, 7 ignored; install and recovery scripts pass.

Untested: physical-screen and physical-mouse use of the new work; drag and drop with non-Glass applications (and none
between the Glass window and the host desktop); real install with the graphics choices; AMD/Intel/hybrid hardware;
THE FINALS. Known: CJK text draws as boxes.
Testing: targeted tests; full run only at the end of a round. After finished work run tools/install.sh.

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

## Round 38 (2026-11-29) — owner: share the source through GitHub, update installed systems, send changes from them
- [x] `nacre-source` (connect, setup, update, send), automatic sending of commits, Claude Studio buttons, images carry
      the tool (tested with a local stand-in repository)
- [ ] Owner: create the private GitHub repository and sign in, then `bash tools/nacre-source connect URL`
- [ ] Try `setup` and `update` on an installed computer

## Round 39 (2026-11-30) — owner: welcome setup, Wi-Fi in installers, cursors, graphics, login pictures, faster tests
- [x] Firefox fills the screen with its buttons (told when maximized or split; reproduced and rechecked with the real Firefox, isolated profile)
- [x] Pointer themes (KDE XCursor packs), hand/text/resize shapes, fewer redraws on pointer movement, warning when the processor draws
- [x] Welcome app: Wi-Fi, multilib + graphics drivers + 32-bit, tools, folders, source and Claude (stand-ins only)
- [x] Wi-Fi page in the live installer, flash writer and first setup
- [x] Lock screen and login screen pictures
- [x] `tools/check.sh`: tests only what changed
- [ ] On real hardware: driver install, cursor feel and lag, login picture, Welcome after a new install

### Round 39 follow-up — owner: administrator password always refused
- [x] Cause: polkit 127+ ships its helper without setuid and starts it from `/run/polkit/agent-helper.socket`; Nacre
  still ran the program itself, which failed before checking anything and was shown as a wrong password. Nacre now uses
  the socket (older setuid helper kept as fallback) and shows the helper's own reason when it cannot check.
- Checked: stand-in socket and dialog tests; the real helper asked about a nonexistent user. Not tried: a real password.

### Round 39 follow-up — owner: pointer smooth on the wallpaper, very laggy everywhere else
- [x] Cause (DRM session): pointer movement over windows or the taskbar, and every frame an app drew, redrew the whole
  desktop on the processor (about 6 ms at 1440p and 12 ms at 4K for one window here, before GPU composition), and the
  pointer's next position waited for it.
- [x] Movement now redraws only when what is under the pointer changes (otherwise shortly after it rests; dragging and
  dock magnification as before). App frames are composed on the GPU over the kept desktop layers.
- Checked: `tools/check.sh HEAD` (compositor tests with a new GPU case, interface library). Not tried on the owner's
  screen. Limits: dragging and hover changes still redraw first; without a working graphics driver app frames still
  redraw everything.

## Round 40 (2026-12-01) — owner, on the installed laptop (Ryzen 5 5500U, 1080p): pointer still very laggy, little load shown
- [x] The earlier fix never ran there: the login screen still started the image's copy (`/usr/local/bin`, built before
  it), while builds install to `~/.local`. **Owner must point the login screen at `~/.local` (command below).**
- [x] Pointer waited for drawing: input and cursor were served by the thread that draws the desktop (session log: 8-64 ms
  a frame; 16.7 ms is the budget). The pointer now has its own thread (docs/GPU.md); a refused frame is retried.
- [x] Little load shown: drawing uses one of 12 processor threads; the graphics chip only composes. Wallpaper no longer
  read through for every frame and layer fingerprints are faster (headless on this GPU: upload 2.8-4.6 ms -> 0.6-1.7 ms).
- Checked: compositor unit tests 10 passed; end-to-end 53 passed, 1 failed (`files_double_click_and_drag_in_the_session`
  fails the same way without these changes); screen, wallpaper and lock scenarios 3 passed; install script test.
- **Not tested: the new pointer thread on a real display and real input devices** (only stand-ins). Drawing itself is
  as slow as before: window dragging, hover effects and animations still run at the desktop's drawing speed.
- Switch (in a terminal): `sudo bash ~/Projects/glass-desktop/tools/install-session.sh --system --prefix ~/.local`
- Back to the image's copy (Ctrl+Alt+F3 at the login screen):
  `sudo sed -i "s|$HOME/.local/bin/|/usr/local/bin/|" /usr/share/wayland-sessions/glass.desktop`

Next: the owner's report from the new build (`grep kms: ~/.local/state/glass-desktop/session.log`). Then cheaper drawing:
redraw only what changed (the sound visualizer redraws every window up to 30 times a second); fix the Files drag test.

## Round 41 (2026-12-03) — owner: faster desktop, measured
- [x] Frame timings (desktop drawing, composing, showing, pointer wait): logged every 5 s, Settings → General → About →
  Speed, optional on-screen readout; `bench_desktop` test at any size (docs/APP_INTERFACE.md)
- [x] A layer is no longer scanned whole for content (touched flag + word-wide scan); picture hashing runs four chains;
  an unchanged wallpaper is no longer read through each frame. 4K bare desktop: drawing 2.6 → 1.0 ms, composing
  5.3 → 0.3 ms, pointer wait 7.9 → 1.3 ms (RTX 3060, this machine)
- [x] Apps draw on pointer movement only when it crosses controls (or when it rests / every 250 ms)
- [x] docs/APP_INTERFACE.md: the `Program` interface and the path of a frame
- [x] Merged with Round 40 from the laptop (pointer thread, wallpaper version, background cache): the laptop's
  versions of the wallpaper and picture-hashing changes were kept, mine were dropped as the same idea. The pointer
  thread is theirs and, as they recorded, was only tried with stand-ins.
- [x] Large see-through boxes blended in a straight loop (also under rounded clips): Settings at 4K 11 → 7.4 ms drawing
- [x] Idle display loop sleeps until woken (clients, helpers) instead of every 3 ms; report line "Wake-ups a second"
- [x] Apps send a frame only when it differs, and only the changed region; bulk colour conversion
- [x] Frame callbacks of minimized windows every 500 ms instead of every frame
- [ ] Not done: caching a desktop-drawn window's drawing when nothing in it changed; moving Settings and the other
  desktop-drawn windows into their own app processes; drawing layers on several cores (windows of separate apps are
  not drawn by the desktop at all)
- Checked here: compositor 67, interface library 113, app host 2 tests; the idle-sleep and hidden-window parts only with
  unit tests (the display loop itself cannot be run without a display)
- [ ] On the owner's screen: frame times with the readout on

### Round 41 follow-up — owner: signing in stays on "Signing in…" for a while after updating
- Cause not yet confirmed (no session log from the laptop here). Before the first picture the session used to wait,
  one after the other, for polkit (system bus), Bluetooth (system bus; may start bluetooth.service), the activation
  environment (the user's systemd) and the tray, notification and screen-sharing services.
- [x] polkit, Bluetooth and the activation environment now start on threads and attach when ready; the login apps wait
  for them (4 s at most). The first picture no longer waits for any of them.
- [x] `startup:` lines in the session log: when each step finished and how long each service took.
- [x] Fixed: Welcome never started in a real session (its start was only in the test path); it now starts with the
  login apps the first time.
- Not tried on a real display. If it still takes long: send the `startup:` lines of `session.log`, and
  `journalctl -b -u greetd` from the same login.

### Round 41 follow-up — owner: window lag
- Measured moving a window (1080p / 4K, RTX 3060): an app's window alone 0.9 + 0.3 ms / 2.5 + 0.5 ms (drawing + composing),
  so the desktop is not the limit there. With a window the desktop draws itself (Settings) open it is 3.3 / 8.8 ms:
  that window is redrawn on the processor every frame, even while another one is moved.
- [x] Smaller see-through boxes (from 2,500 px²) use the straight-loop blend too (a 400×48 box 59 → 36 µs)
- [x] `bench_window_drag` (by hand): `GLASS_BENCH_SIZE=3840x2160 cargo test --release -p glass-compositor --test e2e -- --ignored --nocapture bench_window_drag`
- [ ] Not done: reusing the last frame's layers of windows the desktop draws itself while another window is moved
  (the one change that would remove most of that 8.8 ms), and sharing the glass blur between panes that do not overlap
  (the likely cost on an integrated graphics chip). Both need the owner's frame times first (About → Speed).

### Maintenance 2026-12-04
- [x] glass-ui `sound` test failed whenever `GLASS_SOUNDS=off` was set (as `tools/check.sh` does); the test now clears it. Rest of the workspace (except glass-desktop) passed. No product change, so no reinstall.

### Round 42 (2026-12-06) — owner: screenshots with Print and Super+Shift+S
- [x] Print: whole screen saved to Pictures and put on the clipboard (it used to save only, and only in the GPU session)
- [x] Super+Shift+S: frozen, dimmed screen with Area / Window / Screen choices; saved, copied, notified (docs/SCREENSHOTS.md)
- Checked: end-to-end tests on the processor and the graphics card path (area, window, screen, Escape, saved sizes,
  dimming, clipboard history), shortcut scenarios. Not tried on a real display and keyboard.

### Round 43 (2026-12-06) — owner: integrated graphics, and a redesigned Settings
- [x] Glass blur reads 17 points instead of 33 with no `exp` per point (same picture to 0.01 %); cheaper legibility check
- [x] Glass quality: Automatic / Full / Reduced / Flat, chosen from what a picture costs the graphics (docs/INTEGRATED_GRAPHICS.md)
- [x] Settings: new Home page (computer card, eight tiles that open their pages, quick settings), a line under every page
  title saying what the page is for, Home first in the sidebar and the page Settings opens on; Graphics page shows what
  draws the desktop and the glass quality
- Checked: governor and end-to-end tests, all Settings scenarios (31 tests), Home page test with a picture.
- Not measured: any real integrated chip. Not done: every Settings page was not redesigned one by one (the cards, rows
  and controls are the existing ones).

### Round 44 (2026-12-06) — owner: add as much as possible of the missing list, the keyring first
- [x] Keyring: `glass-keyring` (Secret Service on the session bus; plain and DH sessions; AES-256-GCM on disk; optional
  password; manager and unlock windows; started by the session; Settings link) — checked with libsecret's own
  `secret-tool` on a private bus (store, find, search, replace, clear, restart) (docs/KEYRING.md)
- [x] Screen recording: Super+Alt+R, ffmpeg, GPU session only; a timer on the screen while it runs
- [x] Power profiles (Settings → Power & Battery), hot corners (Settings → Desktop & Taskbar), 3/4-finger swipes
- [x] Calculator and Clocks apps
- Checked: unit and end-to-end tests for each (swipes only as a decision function: not tried on a real touchpad; power
  profiles only with the fake backend and a parser test; recording with real ffmpeg on a test picture).
- [ ] Not done: the input method candidate window (needs a running input method such as fcitx5 to try), annotation
  after a screenshot, backups, media players, phone and device-to-device features, scanners, colour management.
- [ ] Keyring limits: no automatic unlock with the login password; one keyring only.

### Round 45 (2026-12-06) — owner: Bambu Studio
- [x] Found with a headless session on a copy of the real profile (no account data): with NVIDIA's driver every web view in
  Bambu Studio (Home, Device, Online Models, help) was blank (WebKitGTK "Failed to create GBM buffer"); fixed by telling
  WebKitGTK not to use DMA buffers (docs/COMPAT.md). Fresh installs also stop at a certificate-store question: the
  certificate bundle is now named for Bambu Studio and OrcaSlicer.
- Checked: the Home page renders from the session's own launch path; unit test of the settings; glass-start test.
- Not tried: anything needing input (menus, orbiting the 3D view, file dialogs, drag and drop). If something specific
  goes wrong for you in Bambu Studio, tell me what you do and what you see.

### Round 46 (2026-12-06) — owner: Bambu Studio clicks not registering, and laggy windows
- [x] Cause of "buttons that don't register": Bambu Studio's modal dialogs (configuration update, network plug-in download)
  went *behind* the main window as soon as it was clicked, and the main window ignores every click while a modal dialog
  exists. Nacre had no dialog (xdg parent / X11 transient-for) support at all. Dialogs now stay above their owner, come
  forward with it, and open centred on it (bae84dd).
- [x] Lag: the backdrop under a hosted app's picture was a solid fill on the processor (4 ms for a big window, every frame
  of a move); now alpha 254 (fast path). Desktop drawing with two big Bambu windows at 1440p: 12.1 -> 5.4 ms typical.
- [x] Two stale checks fixed: Screenshot shortcut text ran under its control; the sidebar test assumed no scrolling.
- Found with the real Bambu Studio 2.9.1 (copy of a fresh profile, no account) in a headless GPU session with Xwayland
  (Bambu runs as an X11 client there). Probe kept outside the repo (it reaches the network): scratchpad bambu_probe.rs.txt.
- Not fixed: `milestone1_scenario` still fails on "Appearance page lists the shipped wallpapers" (checked with temporary
  data dirs; not looked into); full glass-shell run otherwise 110/112 before these fixes. Not tried: real pointer, 3D view,
  menus/drop-downs of Bambu (my scripted clicks on its File menu were mistimed); lag on a real display.

## Round 47: testing Bambu Studio with scripted input
- New: scripted headless input (`--script`, `--shots`, `GLASS_HEADLESS_SIZE`), documented in docs/COMPAT.md.
- Fixed: slicers get their own `TMPDIR` when `/tmp/bamboo_model` is left unwritable (slicing failed otherwise).
- Open: 3D-canvas click-to-select and Ctrl+O unconfirmed; `type` text not accepted by GTK3 fields.

## Round 48 (2026-12-09) — owner: "buttery smooth" graphics first, then a stronger Liquid Glass look
Plan (owner chose all of it, including the full rewrite): 1 reuse glass blur; 2 frame timing tied to the screen's
refresh; 3 compose and send only what changed; 4 keep unchanged desktop-drawn layers (with the drag-lag work);
5 draw layers on several cores; 6 the desktop's own drawing on the graphics chip (design first); 7 Liquid Glass pass.
- [x] 1 Glass blur reused while nothing under a pane changed (docs/GPU.md). Software renderer at 1080p: composing
  17.2 → 11.2 ms typical. Not measured on a real graphics chip.
- [x] GPU tests can run on Mesa's software renderer without /dev/dri (`GLASS_GPU=software`).
- [x] 2 Animations step by whole refresh periods of the screen, and the first frame after a rest steps one period
  instead of all the idle time (up to 50 ms: animations used to start with a jump). Display session only; the nested
  window presents without vsync and keeps measured time. Unit test only; not seen on a real screen. Side effect: the
  desktop's own clock (caret blink, two-click confirmations) counts less of idle time than before.
- [x] 3 Composing only what changed, and only that region sent to the screens (docs/GPU.md). Pixel-identical to full
  composing in the new test; compositor tests 77 passed on the software renderer. Not tried on a real display.
- [x] 6a GPU rewrite, stage 1 (design: the owner's doc "Nacre: desktop drawing on the graphics chip"): in recording
  mode the canvas keeps each layer's painting calls as a list and paints them when the layer ends (`GLASS_DEFER=off`:
  at once, as before). Test `recorded_painting_gives_the_same_layers_as_painting_at_once`: every Settings page,
  launcher, quick settings, calendar and widgets byte-identical. Drawing time unchanged within noise (3.3-3.9 ms at
  1080p here). glass-ui's lettering and cursor-pack tests fail here with and without this change (missing fonts and
  cursor files in this sandbox).
- [x] 6b Stage 2, part 1: a layer recorded the same way as in the frame before (relative to its origin, so also after a
  move by whole pixels) takes that frame's painted pixels, and the renderers use its key instead of reading the pixels
  (`GLASS_REUSE=off` to compare). A redraw with nothing changed at 1080p: desktop drawing 3.3-3.6 → 0.4-0.5 ms here.
  Dragging Settings is still painted every frame (fractional positions and drag effects; the drag-lag work's
  whole-pixel positions will let it reuse). Tests: `unchanged_layers_are_reused_and_look_the_same` (exact, except a
  shade on 90 edge bytes after a whole-pixel move: tiny-skia's painting is not exactly the same at every offset),
  compositor 77 passed, glass-gpu 7 passed.
- [x] 6c Stage 3: in the display session the desktop's own drawing is painted on the graphics chip: layers are handed
  over as painting calls and painted into their textures by new shaders (shapes as distance fields, text from a glyph
  atlas, pictures as textures; polygons and scaled pictures as small processor-painted patches). `GLASS_RASTER=cpu`
  paints on the processor as before; the nested window always does. Test `gpu_paints_the_desktop_like_the_processor`:
  bare desktop, all 38 Settings pages, launcher and quick settings compared with processor painting, at most 25 pixels
  of a frame differ by more than 48 levels (edge anti-aliasing). Measured on Mesa's software renderer only (release,
  switching Settings pages): desktop drawing 2.4-3.1 → 0.6 ms; composing 7.9-9.1 → 10.7-12.0 ms, because that
  renderer runs the new shaders on the same processor; frame total about the same there (13-16 ms both ways). Not
  measured on a real graphics chip, where the shader work should be small: untested. Found on the way: vertical
  gradients in recorded layers were shifted by the layer's position (the dock and Settings icon tiles showed one flat
  colour instead of their gradient); fixed for both painters. Compositor 78 passed; shell drawing tests 3 passed.
- [ ] 7 Liquid Glass pass, first step (waiting for the owner's opinion): the default look's glass is clearer (clarity
  0.55 → 0.9, tint 0.2 → 0.08, blur 18 → 12), with stronger lens edges (refraction 0.45 → 0.75, bezel 14 → 22), a
  brighter rim (specular 0.18 → 0.4), more depth, rounder windows (14 → 22) and taskbar (14 → 20), and a fainter second
  highlight on the rim facing away from the light (all three glass painters). Text contrast is still held by the
  legibility guard. Only new installs and presets get the new values: saved settings keep theirs. Seen only in
  screenshots from the software renderer; glass-ui and glass-gpu tests unchanged (glass-ui's 2 known failures here).
