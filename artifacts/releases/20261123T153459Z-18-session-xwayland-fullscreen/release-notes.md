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

## Title bar size, display management and UI scale
- Settings > Appearance > Windows: **Title bar height** (24–64 px); icon, title and buttons stay centred.
- New **Displays** page: display name, resolution, refresh rate, physical size and pixels per inch; resolution and refresh-rate switching (KMS backend applies it live); **Scale**: Automatic (chosen from the display's density, adjustable 70–150%) or Manual (75–300%).
- Auto-scale: 24" 1080p → 100%, 34" 3440×1440 → 125%, 27" 4K → 175%, 14" 2.8K → 250%; nested windows use the host's scale factor. The layout always keeps at least 960 units across.
- The whole shell draws in logical units (Canvas scale layer); client buffers honour wl_surface buffer scale, so HiDPI-aware apps are crisp and others are enlarged; pointer input maps physical→logical.
- Tests: display math (5), canvas scale (3), e2e at 200% with real clients (3: HiDPI-aware app, legacy app, layout at 100/150/200%), scenario +12 checks (234 total, 0 failed). Full workspace suite passes.
- Evidence: `display-scale/` (Displays page, 4K at 200%, title bar at 64 px).
- Not verified: KMS mode switching on real hardware.

## Widgets and autostart
- **Widget system** (docs/WIDGETS.md): public `Widget` trait + `Registry`; the shell provides the glass card, grid placement (cells from the top-right, no overlaps), sizes, an edit mode (Super+W / desktop menu / Settings → Widgets) with gallery, drag, resize and remove, widget right-click menu, saved layout. Built-ins: Clock (digital + analog), Calendar (pages months), System (CPU, memory, battery, volume), Notifications. Widgets sit under windows, never steal clicks from them, and are hidden (not lost) on screens too small.
- **Autostart**: XDG autostart entries are launched once at session start.
- New Settings page **Widgets**; desktop menu has Edit widgets.
- Tests: widget unit tests (4), autostart unit test, scenario +14 checks (247 total, 0 failed).
- Evidence: `widgets/` (settings page, desktop, wide clock, calendar paging, edit mode).

## Centered taskbar icons
- Settings → Desktop & Taskbar → **Center icons**: app icons sit in the middle of the bar (horizontally, or top-to-bottom on a side bar) and never run into the status area; off by default. Scenario: 251 checks, 0 failed. Evidence: `widgets/47m-centered-taskbar.png`.

## Client-side decorations (Firefox and other GTK apps)
- Apps that never negotiate xdg-decoration (GTK/Firefox) draw their own title bar; the shell now adds no frame, title bar or padding for them (window rect = app content, input has no title offset), keeps a soft shadow, and honours the app's own move requests (drag its title area; snapping works) and resize requests (approximated by the corner grip). Apps that negotiate server-side decoration (winit, Qt, Glass apps) keep the Glass frame.
- Evidence: `csd/firefox-single-titlebar.png` (real Firefox, one set of window controls). e2e: new `apps_with_client_side_decorations_get_no_shell_frame`; the test client now negotiates decoration like a normal client (`--csd` opts out) and HiDPI redraws on scale change. 22 e2e tests pass.
- Limits: edge/corner-specific resize from the app's border and the app's window menu request are not mapped yet.

## Virtual desktops and overview
- 1–8 virtual desktops (default 4; Settings → Desktop & Taskbar → Virtual desktops). Windows of other desktops are parked (not drawn, hit-tested or in the taskbar). Super+Ctrl+Left/Right switches (wraps), Super+1..8 jumps, Super+Ctrl+Shift+Left/Right sends the active window and follows, title-bar menu has "Move to Desktop N", clicking a taskbar app that runs on another desktop jumps there instead of starting a second copy, a "Desktop N" pill with dots confirms the switch.
- **Overview** (Super+Tab): cards for every desktop with the wallpaper and windows in miniature; click a card or a window; Esc or a backdrop click closes. Windows and apps do not receive the pointer while it is open.
- Reducing the number of desktops folds their windows into the last remaining one (a bug found by the tests where they were lost is fixed).
- Tests: scenario +12 checks (263 total, 0 failed). Evidence: `desktops/`.

## Apps decide their own decorations
- An app that explicitly asks for client-side decorations through xdg-decoration is now granted them (and gets no Glass frame), like one that never negotiates; an app that asks for server-side decoration, or has no preference, keeps the Glass frame (the default). The decision follows the app if it changes its mind. New e2e test (23 pass); full workspace suite passed on the preceding commit state.

## Login, lock screen, accounts
- **Lock screen** (Super+L, Quick Settings, Settings, or after N idle minutes): PAM-checked, rate-limited, shows avatar/name/clock; while locked nothing else is drawn and **no client receives any input** (e2e-verified with a real client, which caught and fixed a pointer-enter leak); fullscreen direct paths cannot bypass it.
- **Settings → Users & Accounts / Login & Security**: account facts, change password/shell/name and add users through a terminal (no passwords in Glass), login manager / session registration / auto-login / greeter status, idle-lock slider, Lock now. The Settings sidebar now adapts its spacing so all 15 pages fit.
- **Glass login screen for greetd** (`glass-greeter`) + **kiosk session** (`glass-session --kiosk`: no shell UI or shortcuts, ends with its client) + `tools/install-greeter.sh` (backs up, never switches your login manager) + docs/LOGIN.md. The `glass-auth` crate holds accounts, PAM and the greetd protocol.
- Also fixed: a hidden taskbar no longer swallows the pointer along the bottom edge of a fullscreen app.
- Tests: glass-auth 10, glass-greeter 5, e2e +3 (26), scenario +27 checks (290), installer script tests. Evidence: `login-security/`.
- Not verified: successful PAM unlock with a real password, greetd + KMS on real hardware.

## Wallpaper pack (generated with ChatGPT through the signed-in Codex CLI)
- 16 clean silk-wave wallpapers (red, orange, amber, yellow, lime, green, teal, cyan, blue, indigo, violet, magenta, pink + silver, graphite, charcoal) generated by ChatGPT's image tool from one generic prompt (no personal or project data was sent), compressed to JPEG (1.3 MB total) and embedded in glass-ui. Settings → Appearance → Wallpaper → Picture, with a thumbnail grid. Tests: every picture decodes and covers 3 screen shapes; colours match their names; grays are neutral. Evidence: `wallpapers/`.

## Settings search
- A search box in every Settings page: type to find any setting across all pages (ranked by label, page and option words, plus synonyms like "wifi", "dark mode", "screen lock"); Enter or a click jumps to the page, scrolls the setting into view and flashes it; Esc / × clears. The index is built by drawing each page off-screen, so new settings are searchable automatically (90 entries today).
- New fast test module (`scenario::focused`, ~25 s) for new features; `glass-shell headless OUT --quick` skips the sweep and clip. Evidence: `settings-search/`.

## Taskbar styles, colour tint, solid-mode polish, macOS-style lock screen
- **Taskbar**: Settings → Desktop & Taskbar has a live-preview **Style** carousel (flip arrows or list): Glass (the floating pill), Windows (flush full-width, centred icons), macOS (menu bar + a dock that hugs its icons, dots, big magnification), GNOME (top bar with Activities and a centred clock + dock), Ubuntu (top bar + flush full-height left dock). Every style is a preset over real options you can then change: **Floating** (gap + corners, or attached and square), **Length** (30–100% of the edge) and **Alignment**, **Shrink to fit**, icon size/spacing, **Magnify on hover**, running-app marker (bar / dot / none), corner radius, centre icons, auto-hide, panel height. Panel styles move the clock and status into the top panel; clock → calendar, status → Quick Settings, Glass menu / Activities → launcher / overview all work.
- **Colour tint**: Settings → Appearance → Colour tint frosts the glass AND the solid surfaces in one of 13 colours (strength, saturation) and can recolour app icons to match. Tones are chosen by luminance, so text stays WCAG AA on every hue in light and dark (found and fixed a yellow-on-dark failure with a new test).
- **Solid mode** (Opaque windows): rebuilt with a surface / card / field / edge tone per palette (warm Paper, cool Mist, pink Blush, deep Midnight/Graphite/Ink/Twilight), white text fields, distinct title bars, palette-coloured edges and a top highlight. Evidence: `tint-solid/`.
- **Lock screen**: new **Lock Screen** page: macOS layout (date over a big clock, you and the password pill below, Sleep / Restart / Shut Down), Centered and Minimal; clock size/weight, date, wallpaper blur and dim (blurred once, not per frame), user, power buttons, battery/Wi-Fi; locking options: idle lock, **dim-and-warn before locking**, **password grace** (any key unlocks for N seconds, default off), **lock before sleep**. Restart/Shut Down on the lock screen ask twice.
- 6 fast focused tests (`cargo test -p glass-shell --lib focused`) + the long scenario (288 checks, 0 failed on the taskbar build). Evidence: `taskbar-styles/`, `tint-solid/`, `lock-screen/`.
- Not done: a custom wallpaper picker, per-style extras like window titles on the Windows taskbar, a separate wallpaper for the lock screen.

## Notifications from other apps
- A real `org.freedesktop.Notifications` service (`glass-shell::notifyd`, zbus): notify-send, browsers, chat apps and scripts now show as Glass pop-ups (with the app's name) and in the notification centre. Replace-in-place (same id), close by the app, per-notification timeouts, persistent (0) and critical (urgency 2: shown even in Do not disturb), markup stripped, `NotificationClosed` sent back (expired / dismissed / closed). Started only in a real Glass session that owns its own bus (never inside another desktop, whose service would conflict); tested on a private D-Bus with the real `notify-send` (11 checks).
- Not done: notification action buttons (ActionInvoked), images in notifications.

## Keyboard and mouse / touchpad settings
- **Keyboard** page: up to four layouts from the system's xkb list (filterable picker), default/remove, switching shortcut (Alt+Shift, Ctrl+Shift, Super+Space, Caps Lock), Caps Lock as Escape / Ctrl / off, Compose key, key repeat delay and rate, and a box to try the layout. Applied **live** in the compositor (no restart): e2e test proves the same key types `y` then `z` after switching to German, Alt+Shift toggles two layouts, and Caps-as-Escape works.
- **Mouse & Touchpad** page: pointer speed, flat response, natural scrolling, left-handed; touchpad tap-to-click, natural scrolling, speed, ignore-while-typing, edge vs two-finger scrolling, finger vs corner clicking. Applied to every libinput device in the bare-metal session as it appears and when changed (settings-to-config mapping is unit-tested; the libinput calls themselves can only run on real hardware, so they are untested here).
- The Settings sidebar adapts to 18 pages. Evidence: `input-settings/`.

## SDDM login screen with a Glass theme, and the installer
- `packaging/sddm/glass`: a Qt Quick SDDM theme in the Glass look (blurred dimmed wallpaper, big clock, avatars, frosted password pill with shake on failure, session chooser, Sleep / Restart / Shut Down), rendered here by the real `sddm-greeter-qt6 --test-mode` inside Glass's own compositor (`sddm/`; the host's account name is blurred in the evidence).
- The installer now installs and enables SDDM with the theme by default (plan unit-tested: 9 tests; a GUI checkbox opts out; autologin goes through SDDM). `tools/install-sddm-theme.sh` puts the theme on an existing SDDM safely (tested in a scratch root).
- Not verified: a full ISO build + VM install and boot with SDDM.

## Administrator prompts (polkit agent)
- Glass is now its own **polkit authentication agent** (`glass-shell::polkit`, zbus): when pkexec, an installer or a disk operation asks for administrator rights, polkitd calls the agent and Glass shows an "Authentication required" dialog (message, details, who to authenticate as, password), takes the keyboard and pointer like the lock screen, and checks the password with polkit's own setuid `polkit-agent-helper-1`: Glass never verifies a password itself. Wrong password: error + pause; Cancel / Esc / a request withdrawn by polkitd close it and answer polkit; several requests queue.
- Tested end to end on a private bus against a fake polkit authority (registration with the session id, begin / cancel / queue) and a fake helper (8 checks). **Not verified against the real polkitd** (registering here would fight the GNOME session's own agent): a real `pkexec` in a Glass session is the first thing to try.

## Bluetooth device details and game controllers
- Bluetooth page: each device says what it is (headphones, keyboard, game controller, ...) and its battery; click one for details: type, battery, **Connect automatically** (BlueZ trust), **Forget** (asks twice). New commands `BtTrust` / `BtForget` through bluetoothctl; `bluetoothctl info` parsing is unit-tested.
- **Game controllers** section: controllers the kernel exposes (joystick handler; motion-sensor and touchpad twins filtered out), connection type, battery from the matching power supply, and a **live test** (two sticks and a button grid) read from `/dev/input/jsN`. Device listing, battery lookup and the joystick event decoding are unit-tested; the test view is exercised with a recorded event file (no real gamepad was available here).
- Not done: pairing new devices from Settings (bluetoothctl still), rumble test, button remapping. Evidence: `bluetooth/`.

## Input method protocols
- The compositor now offers `zwp_text_input_manager_v3` (apps), `zwp_input_method_manager_v2` and `zwp_virtual_keyboard_manager_v1` (IBus / Fcitx engines), verified by an e2e test that lists the globals a client sees. **Not done:** drawing the engine's candidate popup, and no real IBus/Fcitx run (neither was available to drive here). Any local client can bind these protocols, as on other Wayland compositors without a sandbox.

## Not built in this round
- **Screen sharing**: smithay has no screen-capture protocol, so it needs a hand-written wlr-screencopy / ext-image-copy-capture implementation plus an `xdg-desktop-portal` ScreenCast backend and a PipeWire stream. Nothing of that exists yet; until it does, screen sharing in browsers, OBS and chat apps will not work in a Glass session.

## Wallpapers: 52 ChatGPT designs in 4K, smart cropping, cropper, your own pictures, animation
- **36 more designs from ChatGPT** (Apple-like, from minimal gradients and orbs through mesh gradients and frosted glass to silk, marble and landscapes; grayscale included) joined the 16 colours, **AI-upscaled to 4K** with Real-ESRGAN (see `wallpapers2/ai-upscale-vs-bicubic.jpg`). 37 MB of JPEG in `assets/wallpapers/` (installed to the prefix and staged in the ISO).
- **Library** in Settings → Appearance: group chips, thumbnails (cached on disk), play badge on videos; **smart automatic crop** for any aspect ratio (keeps the busiest part); **Crop…** dialog (drag, zoom, shape preview, Automatic/Reset); **Add…** for your own pictures and videos; **animated wallpapers** (video/GIF via ffmpeg) that pause when hidden, locked or on battery. See docs/WALLPAPERS.md.
- Tests: crop maths and smart crop (3), library scanning (2), ffmpeg player (2) as unit tests; a focused end-to-end test covers the grid, group filter, selection, portrait/ultrawide crops, the cropper (zoom, drag, save, automatic), adding a picture, removing it, and playing/pausing/stopping an animated clip (23 checks). The old built-in 16-picture grid stays as a fallback when no wallpaper folder is found.

## Fonts and screen sharing
- **Fonts** (docs/FONTS.md): Settings → Appearance → Font: 7 font themes, picker of installed families, 40 Google Fonts families downloaded on demand (real Inter download verified), glyph fallback to Noto Sans. Screenshots in fonts-sharing/.
- **Screen sharing** (docs/SCREEN_SHARING.md): Glass is an xdg-desktop-portal ScreenCast backend serving a PipeWire stream. `tests/screencast.rs` drives the *real* xdg-desktop-portal on a private bus with a PipeWire consumer that received the red/blue test picture; the shell test covers the question, indicator, Stop and refusal. NOT verified with a real browser/OBS in a live KMS session; whole screen only.
- The long scenario was repaired: its Security/Lock Screen step order and wallpaper block now follow the current pages and the wallpaper library.

## VM test round: installer, resizing, lag (2026-11-26)
Found by the user in a QEMU VM, reproduced and fixed; verified in a second VM with the same virtual GPU (virgl) over VNC.
- **Installer had no frame and a black background, and could be cut off**: Glass apps were treated as drawing their own title bar (so no frame, no keyed glass). Glass apps now always get the frame; the installer scales its layout to any window size; its buttons/fields are solid (see-through fills blended with the colour key and came out black).
- **Screen did not follow the VM window**: the KMS session now watches udev and switches to the display's new preferred mode (verified 1280x800 -> 1600x960); old scanout buffers are freed. `tools/glass-vm.sh` also uses `zoom-to-fit`.
- **Lag**: measured in the VM. (1) no cursor plane: the whole desktop was redrawn to move the pointer -> hardware cursor; (2) frames took ~16 ms and each waited for the previous page flip: ~38 fps -> draw one frame ahead: ~59 fps while moving; (3) a visible widget made the desktop redraw forever (~64 fps idle) -> redraw on change plus once a second (~1.4 fps idle); unchanged GPU layers are no longer re-uploaded. The virgl GPU renderer (16 ms) is faster than the CPU renderer (75 ms) there and stays the default. The remaining per-frame cost is CPU scene drawing (~9 ms) and GPU read-back (~6 ms); direct GPU scanout is not implemented.
- **Also found in the VM's log**: the polkit agent could never register with the real polkit (object path sent with the wrong D-Bus type; the test's fake authority had the same mistake). Fixed; the VM log shows it registered.
- Frame timing is written to the session log every 5 s while drawing; `GLASS_DEBUG_INPUT=1` logs button events; `GLASS_NO_HW_CURSOR=1` turns the cursor plane off.
- Not verified: a full install from this ISO; real hardware (hardware cursor, hotplug).

## Settings, Task Manager, branding and polish (2026-11-26, round 24)
- Settings reorganised (macOS-like tree from one page registry, sub-pages with back button, scrolling sidebar); drop-downs for long choices in Settings and the installer (time zone, language, searchable).
- Task Manager (Processes, Performance, Startup) — docs/TASK_MANAGER.md.
- Icon styles (Tinted/Clear/Dark) for all icons including other apps'; animation packs and settings; window button size, title text size and shadow; taskbar hover previews.
- Glass logo on the launcher button, installer, About, greeter and SDDM theme.
- Fixes: Files and installer are real glass (alpha, no black boxes); the Settings glass preview no longer scrolls off its page; silk wallpaper edges and downscaled pictures are smooth; arrows no longer render as boxes.
- Speed: clip masks built directly, pixel-exact app surfaces blitted, layer buffers reused, thin LTO: scene benchmark (1280x800, Settings + hosted app) 15.9 -> 9.9 ms per frame on this machine.
- Found by the final test run and fixed: clicks on a dialog (cropper, add picture, fonts, screen share, password prompt) also reached what was underneath; Settings rows scrolled under the title/search box and could be hidden or mis-clicked there (the page header is now fixed). The install-script test had been failing since the wallpapers were added (stale file count; install/uninstall themselves were correct).
- Test status for this round: all shell focused tests, the long scenario, 28 compositor end-to-end tests, GPU, UI, installer, auth, greeter, files, screen-share portal test and install scripts pass (the last fixes were re-verified by rerunning the affected suites rather than one single full run).

## Default apps, Open With, Photos and Image Viewer, graphics reading (2026-11-26, round 25)
- **Default apps**: Settings → General → Default Apps (browser, video, music, pictures, PDF, text, archives). Video and audio open in **VLC**, pictures in the Image Viewer, PDF and web files in the browser. Choices go to `glass-mimeapps.list`; the shared `mimeapps.list` is only read. `xdg-open` in a Glass session follows the same rules.
- **Files**: right-click (or the Menu key) → Open, Open with, Another application…, Always open … with….
- **Photos** and **Image Viewer** (new `glass-photos`): picture library with background thumbnails; viewer with animated GIF/APNG/WebP, zoom, pan, rotate, details, full screen. docs/APPS.md.
- **Taskbar**: GPU usage beside the clock (all bar styles and edges), click for the Task Manager; can be turned off; a sleeping adapter is not woken.
- **ISO and installed system**: new apps, VLC with codec plugins, and Firefox (neither list shipped a browser before, so PDF and links had nothing to open in).
- Found while testing and fixed: in searchable drop-downs a pointer resting over the list overrode the typed search result.
- Screenshots in apps-round25/.
- Verified: one full run of `cargo test --release --workspace` passed (shell long scenario and focused tests, compositor end-to-end, Files, Photos, UI, GPU, installer, auth, greeter), plus the three install-script tests; the three apps were started in a headless Glass session (live-session-*.png); the graphics meter read this machine's NVIDIA card. Not verified: VLC and Firefox opening files inside Glass OS (the ISO has not been rebuilt with them), Intel/AMD readings on real hardware, AVIF/HEIC/JXL through ffmpeg.
