# Build and release evidence (chronological)
- 2026-11-23T00:11Z – milestone1 – rev 937d295 – `artifacts/releases/20261123T001153Z-milestone1/` – 8 real screenshots, test/scenario/selftest logs, release-notes.md. 18/18 scenario checks pass; ~33 fps CPU (below 60 fps target, documented). Evidence dir is git-ignored (large files); this index is tracked.
- 2026-11-23T00:22Z – 8ab-notifications-settings – `artifacts/releases/20261123T002220Z-8ab-notifications-settings/` – toasts, settings pages, text size, high contrast; 30/30 checks pass, 10 screenshots inspected.
- 2026-11-23T00:38Z – 10-liquid-glass-optics – `artifacts/releases/20261123T002820Z-10-liquid-glass-optics/` – CPU refraction/chromatic aberration/rim light, Glass settings page; 32/32 checks, before/after crops inspected; 43 ms/frame CPU.
- 2026-11-23T00:55Z – 10b-gpu-shader – `artifacts/releases/20261123T003429Z-10b-gpu-shader/` – WGSL liquid-glass shader validated + executed on llvmpipe (Vulkan, GL), parity with CPU; real NVIDIA GPU BLOCKED (driver mismatch).
- 2026-11-23T00:41Z – 11-fluid-motion – `artifacts/releases/20261123T003725Z-11-fluid-motion/` – spring animations, 38/38 checks, mp4 clip (virtual 60 Hz) + contact sheet; real-time smoothness limited by CPU renderer.
- 2026-11-23T00:46Z – 8cd-files-notes – `artifacts/releases/20261123T004518Z-8cd-files-notes/` – read-only Files app, Notes caret/save/open, safety checks, unicode round trip; 57/57 checks; 3 new screenshots inspected.
- 2026-11-23T01:00Z – 13a-compositor – `artifacts/releases/20261123T005937Z-13a-compositor/` – real Wayland compositor hosting external clients (in-repo client, wev, kitty); 3/3 e2e tests; 6 screenshots inspected. Standalone DRM session (13c) NOT done/untested.
- 2026-11-23T01:12Z – 13d-launcher-apps – `artifacts/releases/20261123T010328Z-13d-launcher-apps/` – launcher lists/launches installed apps (98 found on this machine), 18 workspace tests + 57 scenario checks pass; screenshots inspected.
- 2026-11-23T01:20Z – 12-customization – `artifacts/releases/20261123T011038Z-12-customization/` – glass presets, opacity, dock left/bottom, docs/UX.md; all scenario checks pass; screenshots inspected.
- 2026-11-23T01:35Z – 7-supervisor – `artifacts/releases/20261123T011751Z-7-supervisor/` – bounded one-run-per-invocation supervisor; 24/24 tests against a fake claude; real-service behaviour unverified; no UI so no screenshots.
- 2026-11-23T01:55Z – 9a-install-recovery – `artifacts/releases/20261123T012542Z-9a-install-recovery/` – install/uninstall (23 checks), settings recovery (7 e2e + 5 unit); no UI changes; one unexplained earlier settings-checksum change recorded.
- 2026-11-23T02:05Z – 9b-accessibility – `artifacts/releases/20261123T012856Z-9b-accessibility/` – adaptive WCAG-AA legibility (4.63:1 worst over real wallpaper), keyboard reach of dock/windows/all settings controls, reduced motion; 81 scenario checks + workspace tests pass; screenshots inspected. No screen reader support.
- 2026-11-23T02:20Z – 9c-viewports – `artifacts/releases/20261123T013538Z-9c-viewports/` – 6 viewports 1024x600..4K, window-fitting bug found+fixed, idle frame skipping; privacy leak in first captures deleted and regenerated with a fixture; other hardware BLOCKED; CPU ~90-150 ms/frame while animating.
- 2026-11-23T02:35Z – 14-wm-services – `artifacts/releases/20261123T015257Z-14-wm-services/` – min/max + dock parking, Wi-Fi/sound/Bluetooth/power services + Quick Settings, wgpu glass compositor (llvmpipe-verified), glass options, Files as separate package; 114 scenario checks + e2e 6 + gpu 4 + files 8; hardware GPU BLOCKED by driver mismatch (reboot).
- [20261123T123004Z-15-taskbar-settings-glass](artifacts/releases/20261123T123004Z-15-taskbar-settings-glass/release-notes.md) — single taskbar, macOS-style Settings, fluid GPU glass morphs
- [20261123T130056Z-16-themes-snap-pin-browser](artifacts/releases/20261123T130056Z-16-themes-snap-pin-browser/release-notes.md) — light/dark palettes, Silk wallpaper, pin/unpin, snap layouts, default browser, window frame settings
- [20261123T144004Z-17-polish-mac-win-features](artifacts/releases/20261123T144004Z-17-polish-mac-win-features/release-notes.md) — alignment/clipping fixes, Alt+Tab, Super keys, edge snapping, calendar + notification centre, OSD, tooltips, menus, Spotlight-style launcher, Mac/Windows buttons, auto-hide
- [20261123T153459Z-18-session-xwayland-fullscreen](artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/release-notes.md) — bootable session (DRM/KMS + installer), Xwayland, popups/subsurfaces/clipboard, fullscreen + direct path, pointer lock, icons, terminal apps

## Round 19 (title bar, displays, UI scale)
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/display-scale/: Displays page, 4K at 200%, title bar at 64 px, scenario log. Notes in that release's release-notes.md.
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/widgets/: widget screenshots and scenario log.
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/login-security/: lock screen, Settings pages, greeter (docs/LOGIN.md).

## Round 22 (wallpapers, fonts, screen sharing)
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/wallpapers2/: ChatGPT contact sheets, AI-upscale comparison, wallpaper UI.
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/fonts-sharing/: font picker/themes and screen-sharing question/indicator screenshots, check logs, real-portal end-to-end test log.
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/vm-iso-20261126/ and ui-round24/: VM fixes; Settings tree, icons, animations, Task Manager, taskbar previews, branding screenshots.
- artifacts/releases/20261123T153459Z-18-session-xwayland-fullscreen/apps-round25/: default apps, Open With, Photos, Image Viewer, graphics reading screenshots (unit-test renders and headless session captures).

## Round 27
- [20261127T142835Z-27-notes-editor-calendar](artifacts/releases/20261127T142835Z-27-notes-editor-calendar/release-notes.md) — sticky notes (Markdown, colours, session keyboard and clipboard); Markdown reader; code editor; calendar with Google sync; Files sort/trash/properties; Markdown Editor; Graphics page; installer graphics; final verification (final/)

## Round 28
- [20261127T180334Z-28-feedback](artifacts/releases/20261127T180334Z-28-feedback/release-notes.md) — drag between windows, mouse side buttons, sticky notes as widgets, local-only calendar
- [20261128T045523Z-29-owner-list](artifacts/releases/20261128T045523Z-29-owner-list/release-notes.md) — the owner's list: notes typing, feedback app, window gaps, paused hidden widgets, clock, media and visualizer widgets, shortcut widgets and icons, screen blanking, shortcut settings, languages and emoji, Software app and updates, printing, sounds, wavy sliders and electric border, Claude Studio
- [20261128T081926Z-30-owner-next-list](artifacts/releases/20261128T081926Z-30-owner-next-list/release-notes.md) — round 30: taskbar, wallpapers, Spotlight, the Nacre name, boot loading screen and recovery, hello setup, installer with LUKS, flash writer, ISO Creator, firewall, Sound Studio, external drives, night light, layout audit; verified in virtual machines

## Round 31
- [20261128T142348Z-31-power-menu-logo](artifacts/releases/20261128T142348Z-31-power-menu-logo/release-notes.md) — power menu in the taskbar status area; plain white logo on the loading screens

## Round 32
- [20261128T193556Z-32-feedback-and-sync](artifacts/releases/20261128T193556Z-32-feedback-and-sync/release-notes.md) — the Feedback list: taskbar, displays, icons, sound, Sound Studio, file picker, clipboard, notifications, dragging effects, VLC, Flathub; and Cloud Sync

## Round 33
- [20261128T233647Z-33-improve-nacre](artifacts/releases/20261128T233647Z-33-improve-nacre/release-notes.md) — Claude Studio can improve Nacre itself

## Round 34
- [20261129T161646Z-34-nacre-wallpaper-themes](artifacts/releases/20261129T161646Z-34-nacre-wallpaper-themes/release-notes.md) — Nacre wallpaper in 15 colours, 38 theme presets

## Round 35
- [20261129T174344Z-35-fonts-remote-ssh-network](artifacts/releases/20261129T174344Z-35-fonts-remote-ssh-network/release-notes.md) — Google and widget fonts, SSH, Remote Desktop, firewall, networking

## Round 36
- [20261129T211915Z-36-picker-and-cursor](artifacts/releases/20261129T211915Z-36-picker-and-cursor/release-notes.md) — cursor placement in every text box, Claude Code prompt clicks, file picker wherever a path is set

## Round 37
- [20261130T002947Z-37-installer-scaling](artifacts/releases/20261130T002947Z-37-installer-scaling/release-notes.md) — installer and flash writer fill the monitor; lag fixed

## Round 38
- [20261130T030411Z-38-source-sync](artifacts/releases/20261130T030411Z-38-source-sync/release-notes.md) — share the source through GitHub

## Round 39
- [20261130T155819Z-39-welcome-cursors-firefox](artifacts/releases/20261130T155819Z-39-welcome-cursors-firefox/release-notes.md) — Welcome, pointer packs, Firefox fix, login pictures
