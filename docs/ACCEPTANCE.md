# Roadmap acceptance criteria (items 7–9; 1–6 done, see artifacts/INDEX.md)
Order: 8 (product features) -> 7 (supervisor, independent) -> 9 (install/recovery/accessibility/hardware).
Each item needs: passing automated checks, a log, and (if visible) inspected real screenshots under artifacts/releases/.

## 8a Notifications  [visible]
- Desktop::notify(title, body) shows a glass toast stack top-right; auto-dismiss after 5 s; click dismisses; max 4 shown.
- "Do not disturb" setting (persisted) suppresses toasts. Reduced motion = no slide animation.
## 8b Settings expansion  [visible]
- Settings window has pages (sidebar): Appearance, Notifications, Accessibility. All values persist and reload; old settings files still load.
- Accessibility page: text scale (small/normal/large) applied to shared text; high-contrast toggle.
## 8c Files app  [visible]
- Lists a real directory (dirs first, sorted), navigates into folders/up, shows sizes, keyboard Up/Down/Enter/Backspace; never writes or deletes.
- Verified against a fixture directory; screenshots never show personal files.
## 8d Basic document editing  [visible]
- Notes: Save/Open plain-text files (atomic write), caret movement (Left/Right/Home/End), dirty marker, opening a .txt from Files opens it in Notes.
- Round-trip test: save then reopen yields identical text incl. unicode.
## 7 Bounded continuation supervisor  [no UI]
- Verified CLI interfaces recorded (claude -p, --resume, --model, --max-budget-usd). Script has explicit enable switch (default off), daily window, cooldown, retry cap, lock against overlap, error classification (quota / auth / build / network / unknown), stops on unknown, honours reset info only if the CLI reports it.
- Tested ONLY against a fake `claude` stub; no claim of real automatic resumption.
## 9a Install + recovery
- `tools/install.sh --prefix P` installs binary + .desktop entry, `--uninstall` removes only what it installed; tested with temp prefix (host untouched).
- Corrupt settings: backed up to settings.json.bak and defaults used; `--reset-settings` flag; tested.
## 9b Accessibility
- Automated WCAG contrast test (>=4.5:1 text on glass/opaque over worst-case wallpaper), high-contrast mode, full keyboard reach of launcher/dock/windows, reduced motion verified.
## 9c Broader hardware
- Only this machine is available. Test other viewports (1024x600, 1920x1080, 2560x1440, HiDPI-like) in software; record that other GPUs/hosts are BLOCKED (no hardware access).

# Added by user request (roadmap 10–13). Order: 10 -> 11 -> 8c/8d -> 12 -> 13 -> 7 -> 9
## 10 Liquid-glass optics  [visible]
- Glass material refracts the backdrop in an edge bezel (lens distortion), with per-channel (RGB) displacement = chromatic aberration, plus normal-dependent specular rim. Parameters (refraction, chromatic, bezel) are tokens driven by persisted settings; 0 disables each effect; opaque mode and high contrast bypass it.
- Tests: unit test that refraction=0 reproduces the old output and refraction>0 changes only bezel pixels; chromatic>0 yields R/B channel difference at the rim. Screenshots show visible bending of wallpaper detail at window/dock edges (zoomed crops inspected).
- GPU: WGSL shader with the same maths, validated by naga in a test; actual GPU execution only if a working adapter exists (host NVIDIA driver mismatch => likely BLOCKED; record exact result).
- Perf measured and recorded.
## 11 Fluid motion  [visible]
- Spring (critically/under-damped, velocity-preserving) primitive replaces eased tweens for window open/close, dock hover magnify, launcher, toasts; interrupting an animation keeps velocity (tested). Reduced motion = snap.
## 12 UX + customization  [visible]
- Settings "Glass" page: refraction, chromatic aberration, blur, bezel width; theme presets (e.g. Clear, Frosted, Dark); dock size/position (bottom/left). All persisted; documented in docs/UX.md with the design principles (not a ChromeOS copy).
## 13 Real desktop session  [partly host-gated]
- Wayland compositor binary (smithay if buildable from crates + present system libs; otherwise record exact blocker) that runs nested inside the host session and hosts at least one real external Wayland client (verified with a screenshot + log).
- Standalone-session (DRM/libseat) mode and display-manager entry file `glass-desktop.desktop` + start script provided in repo and validated by file checks. Installing into /usr/share/wayland-sessions needs root: NOT done without user approval; instructions documented. Standalone DRM run cannot be tested nested-safely on this host without switching VT => record as untested unless the user runs it.

## 13 split (decided 2026-11-23)  — order is now 13 before 12
- 13a Compositor core (smithay, wayland_frontend only; software blits into the glass shell): globals wl_compositor, wl_shm, xdg_shell, wl_seat (pointer+keyboard), wl_output. External xdg toplevels appear as glass windows (titlebar, move, resize, close) with their content composited. Input forwarding (pointer, keyboard), configure on resize, close request.
  Verification: an in-repo test client (separate process) AND the third-party clients `wev` (and `kitty` if it works in shm mode): window appears, pixels match, injected pointer/keyboard events arrive with correct surface-local coordinates, resize configure received, close handled; screenshot of the composed desktop.
- 13b Nested frontend `glass-session` (winit window on the host) + headless frontend (tests).
- 13c Standalone login session (DRM/KMS + libseat + libinput): NOT implemented/tested here. Running it would take over a VT/GPU from the live GNOME session and the NVIDIA driver is mismatched, so it needs the user to test on a spare VT/machine. A session entry will NOT be shipped until that backend exists and has run. Record as BLOCKED pending user approval.

## 13d Launch external applications (added 2026-11-23, needed to use Glass as a real desktop)
- Launcher lists installed applications from XDG .desktop files (Name, Icon fallback, Exec with field codes stripped, NoDisplay/Hidden respected), searchable; launching spawns the app with WAYLAND_DISPLAY pointed at the compositor. Verified with a fixture applications dir and a real spawn (test client).
