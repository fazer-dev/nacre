# Feature matrix: KDE Plasma, macOS, Windows → Glass

Status: ✅ done and tested · 🟡 partial (what is missing is in the note) · ⬜ not started.
Source column: **K** = KDE Plasma, **M** = macOS, **W** = Windows (a feature in several is listed once with all letters).
Rows marked ▶ are the working queue; the list is ordered roughly by how much it matters to daily use.

## 1. Session and boot
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 1.1 | Selectable from the login manager (wayland-sessions entry) | K M W | 🟡 | `tools/install-session.sh` registers `glass.desktop`; the entry + `glass-start` are tested; the single `sudo` step is yours and a real login has not been tried |
| 1.2 | Runs on bare KMS (no host compositor) | K | 🟡 | `glass-session --drm`: libseat + libinput + KMS dumb buffers, vsynced page flips, VT switching, software cursor; `--probe` lists displays. Refuses cleanly inside another desktop; not yet run on a bare console |
| 1.3 | Session start script (env, D-Bus, logging, crash fallback) | K | ✅ | `tools/glass-start` (env, session bus, log + previous log, args override, tested) |
| 1.4 | Log out / restart / shut down | K M W | ✅ | Quick Settings power menu (logind) and desktop-menu Log out / Ctrl+Alt+Backspace |
| 1.5 | Lock screen | K M W | ✅ | macOS / Centered / Minimal layouts, blurred wallpaper, clock/date/user/power/status options, password grace, dim-warning before the idle lock, lock before sleep (Settings → Lock Screen); Super+L / Quick Settings / idle timer; PAM password check; no input reaches any client while locked (e2e-tested). See docs/LOGIN.md. Not: loginctl lock-session signal, DPMS blanking, other auth factors; a successful real-PAM unlock is untested |
| 1.6 | Autostart apps | K W | ✅ | XDG autostart (user + /etc/xdg; Hidden / OnlyShowIn / TryExec / X-GNOME-Autostart-enabled honoured, user file overrides system one); started once when a session begins |
| 1.7 | Multi-monitor | K M W | ⬜ | one output today |
| 1.8 | HiDPI / fractional scaling | K M W | ✅ | automatic scale from the panel's pixel density (EDID size) or resolution, 25% steps; Settings > Displays: Automatic (+ adjust 70–150%) or Manual 75–300%; layout stays ≥960 units wide; outputs advertise the integer scale, HiDPI-aware apps render 1:1, other apps are enlarged; pointer/cursor scale. Fractional per-app rendering (wp-fractional-scale) not yet |
| 1.9 | Suspend/idle management, screen blanking | K M W | 🟡 | dim, DPMS off, lock, sleep, battery/mains times, lid (docs/POWER.md); untested on real hardware |

## 2. Windows
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 2.1 | Move / resize / minimize / maximize / close | K M W | ✅ | |
| 2.2 | Fullscreen (client request, F11) | K M W | ✅ | xdg_toplevel.set_fullscreen, X11 fullscreen, F11 / Super+F; no frame, no taskbar, inert chrome |
| 2.3 | Borderless-fullscreen games detected automatically | W | ✅ | a buffer exactly the size of the output becomes borderless fullscreen and the app is told |
| 2.4 | Snap layouts flyout, edge/corner snapping, Super+arrows | W K | ✅ | |
| 2.5 | Alt+Tab switcher | K M W | ✅ | |
| 2.6 | Task view / Mission Control / Overview | K M W | ✅ | Super+Tab: every desktop as a card (wallpaper + windows in miniature); click a card or a window to jump. No live window thumbnails or drag between desktops yet |
| 2.7 | Virtual desktops / Spaces | K M W | ✅ | 1–8 desktops (Settings → Desktop & Taskbar); Super+Ctrl+←/→, Super+1..8, Super+Ctrl+Shift+←/→ moves the window, 'Move to Desktop N' in the title menu; the taskbar shows the current desktop's windows and a click on an app running elsewhere jumps there; on-screen desktop pill. No per-desktop wallpaper |
| 2.8 | Always on top, keep-above/below | K W | ⬜ | ▶ |
| 2.9 | Window menu (title-bar right-click) | K W | ✅ | |
| 2.10 | Traffic-light or right-side buttons | M W | ✅ | |
| 2.11 | Tiling (KWin tiles) | K | 🟡 | halves/thirds/quarters via flyout; no custom tile editor |
| 2.12 | Popups, menus and drop-downs of apps | K M W | ✅ | xdg_popup with positioner, grab dismissal, input routing |
| 2.13 | Subsurface content (video, web views) | K M W | ✅ | subsurfaces composited at their offsets; pointer focus goes to the deepest surface |
| 2.14 | Server-side decorations negotiation | K | ✅ | xdg-decoration: clients are asked for server-side decoration |
| 2.15 | Window rules (per-app size/position/desktop) | K | ⬜ | |
| 2.16 | Focus follows mouse option | K | ⬜ | |
| 2.17 | Window thumbnails (taskbar hover, switcher) | W M | ⬜ | |
| 2.18 | Dim/animate minimize to dock (genie) | M | 🟡 | scale-from-icon on the GPU path |

## 3. Taskbar / Dock / Panel
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 3.1 | Pinned + running apps, indicators | K M W | ✅ | |
| 3.2 | Position (4 edges), auto-hide, icon size | K M W | ✅ | plus floating / attached, length, alignment, shrink-to-fit, icon spacing, magnification, running marker; five styles (Glass, Windows, macOS, GNOME, Ubuntu) with a live preview, three of them with a top panel |
| 3.3 | Pin / unpin, context menu, tooltips | K M W | ✅ | |
| 3.4 | Show desktop | W K | ✅ | |
| 3.5 | System tray (Wi-Fi, sound, battery, clock) | K M W | ✅ | |
| 3.6 | StatusNotifier tray icons from apps (menus, tooltips, scroll) and old X11/XEmbed icons | K M W | ✅ | docs/TRAY.md |
| 3.7 | Badges / progress on icons | M W | ⬜ | |
| 3.8 | Jump lists / app actions (desktop-entry Actions) | W K | 🟡 | desktop-entry Actions in right-click menus of pinned apps and launcher tiles; no per-window jump list |
| 3.9 | Widgets / Plasmoids | K W | ✅ | desktop widget system: grid, edit mode + gallery, resize, Settings page, saved layout; clock, calendar, system, notifications; public `Widget` trait + registry for apps (docs/WIDGETS.md). No per-widget settings or third-party loading yet |
| 3.10 | Desktop sticky notes (Stickies / KNotes) | M K | ✅ | Markdown with text colours and check boxes, in-place editing with VS Code keys, paper colours, clipboard, saved safely (docs/STICKY_NOTES.md); not per virtual desktop |
| 3.10 | Reorder icons by dragging | M W | ⬜ | |

## 4. Launcher and search
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 4.1 | App grid with search | K M W | ✅ | |
| 4.2 | Calculator and web address in the search box | M W K | ✅ | |
| 4.3 | Real application icons (icon themes, SVG) | K M W | ✅ | icon themes (hicolor, KDE layout, pixmaps), PNG and SVG; letter tile when an app has no icon |
| 4.4 | Terminal apps launch in a terminal | K | ✅ | Terminal=true apps run in $TERMINAL or the first installed emulator |
| 4.5 | File search, recent files | M W K | ⬜ | |
| 4.6 | Unit/currency conversion, definitions | M | ⬜ | |
| 4.7 | App categories / folders | K M W | ⬜ | |
| 4.8 | Launch feedback (bounce / spinner) | M K | ⬜ | |

## 5. Notifications and quick controls
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 5.1 | Toasts, Do not disturb, history, calendar | K M W | ✅ | |
| 5.2 | Notifications from other apps (freedesktop.Notifications) | K M W | ✅ | D-Bus service: pop-ups with the app name, replace / close / timeouts / critical, Do not disturb; no action buttons or images yet |
| 5.3 | Quick settings (Wi-Fi, Bluetooth, volume, brightness, dark mode) | M W K | ✅ | |
| 5.4 | Volume/brightness pop-ups and media keys | M W K | ✅ | |
| 5.5 | Night light / colour temperature | K M W | ⬜ | |
| 5.6 | Focus modes / schedules | M W | ⬜ | |
| 5.7 | Media controls (MPRIS) | K M W | ✅ | Now playing widget and media keys; Visualizer widget (docs/WIDGETS.md) |

## 6. Settings
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 6.1 | Categorised settings with search | M K W | ✅ | search box on every page: live index of every setting, ranked, jump + highlight |
| 6.2 | Appearance: light/dark/auto, palettes, wallpaper, accent | M K W | ✅ | |
| 6.3 | Network, Bluetooth, Sound, Power | M K W | ✅ | |
| 6.4 | Default apps (browser, video, audio, pictures, PDF, text, archives) | W K | 🟡 | Settings → General → Default Apps; no mail or terminal choice yet; docs/APPS.md |
| 6.5 | Display: resolution, refresh rate, scale, arrangement | M K W | 🟡 | Displays page: info (size, ppi), resolution + refresh switching on KMS, scale auto/manual. No multi-monitor arrangement yet |
| 6.6 | Keyboard layouts, repeat rate, shortcuts editor | M K W | 🟡 | up to 4 xkb layouts with a filterable picker and switching shortcut, Caps Lock / Compose behaviour, key repeat, try-it box, applied live; no shortcuts editor |
| 6.7 | Mouse/touchpad: speed, natural scroll, tap | M K W | ✅ | pointer speed, flat response, natural scrolling, left-handed; touchpad tap, scrolling, clicking, ignore-while-typing (libinput, bare-metal session; untested on real devices) |
| 6.8 | Users, language, time zone, date format | M K W | 🟡 | Users & Accounts page (info, password/shell/name via terminal, add user helper); Login & Security page. No language, time zone or date format yet |
| 6.9 | Privacy: camera/mic/location indicators | M W | ⬜ | |
| 6.10 | Gaming: game mode, VRR, tearing | W K | ▶ | |
| 6.11 | Colour tint for glass and solid surfaces, tinted icons | — | ✅ | Settings → Appearance → Colour tint (13 colours, strength, saturation); luminance-matched so text stays AA on every hue |
| 6.12 | Wallpaper library | M K W | ✅ | 52 ChatGPT designs upscaled to 4K with Real-ESRGAN (colours, minimal, mesh/glass, scenes, abstract), group chips + thumbnails; smart automatic crop for any aspect ratio; interactive cropper (drag, zoom, shapes); add your own pictures and videos; animated wallpapers (ffmpeg, pause when hidden/locked/on battery). docs/WALLPAPERS.md. Not: per-monitor, slideshow, time-of-day |
| 6.13 | Fonts | M K W | ✅ | system font picker, 7 font themes, any Google font, per-widget font/size/bold, glyph fallback. docs/FONTS.md. Not: hosted apps' fonts, weights/sizes, variable axes |
| 6.15 | Task Manager | K M W | ✅ | Processes (sort, search, end task), Performance graphs + hardware, Startup manager. docs/TASK_MANAGER.md |
| 6.16 | Settings tree, drop-downs, icon styles, animation packs | K M W | ✅ | docs/SETTINGS.md |
| 6.17 | Taskbar window previews | M W | ✅ | hover an app: name + live thumbnails, click to focus, close button |
| 6.14 | Screen sharing | K | 🟡 | xdg-desktop-portal ScreenCast backend + PipeWire stream, 'Share your screen?' question, red Stop pill; tested with the real portal frontend and a PipeWire consumer. Whole screen only; untested with a real browser/OBS in a live session. docs/SCREEN_SHARING.md |

## 7. Files and apps
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 7.1 | File manager (tabs, places, breadcrumbs, history, search, thumbnails, preview, drives) | K M W | ✅ | docs/FILES.md |
| 7.2 | Create/copy/move/delete/rename, Trash, undo, permissions | K M W | ✅ | asks before overwriting; freedesktop Trash |
| 7.11 | Pack and unpack archives, with passwords | K M W | ✅ | docs/FILES.md |
| 7.12 | Code / text editor (Kate, VS Code essentials) | K W | ✅ | Glass Editor: tabs, tree, quick open, command palette, find/replace, search in files, multi-cursor, highlighting, VS Code keys, hot exit (docs/EDITOR.md); no extensions or language servers |
| 7.13 | Calendar | M W | 🟡 | month/week/day, local and repeating events (docs/CALENDAR.md); no reminders, invitations, extra calendars or online sync |
| 7.14 | Markdown editor with preview (Ghostwriter, MarkText) | K | ✅ | split preview, toolbar, colours, check boxes (docs/APPS.md) |
| 7.15 | Graphics driver and gaming readiness page | K | ✅ | cards, driver/Vulkan/32-bit/Proton/ntsync checks, NVIDIA Settings, other-card launch (docs/GRAPHICS.md) |
| 7.16 | Installer graphics step and safe-graphics boot entry | K | 🟡 | tests only: no install or ISO boot with them yet; AMD/Intel/hybrid untested on hardware |
| 7.3 | Drag and drop between apps | K M W | 🟡 | data-device DnD globals + grabs enabled; not exercised between real apps yet |
| 7.4 | Clipboard between apps | K M W | ✅ | clipboard and primary selection between Wayland clients (wl-clipboard round trip tested); wlr-data-control for clipboard tools |
| 7.5 | Clipboard history | W K | ⬜ | |
| 7.6 | Screenshots / screen recording tool | M W K | 🟡 | full-frame PNG; no region tool |
| 7.7 | Text editor (Notes) | K M W | ✅ | basic |
| 7.8 | Terminal, image viewer, media player | K M W | 🟡 | own Photos library and Image Viewer (animations included); VLC is the media player, Kitty the terminal; docs/APPS.md |
| 7.10 | Open with / change default from the file manager | K M W | ✅ | right-click or Menu key in Files |
| 7.9 | Emoji picker | M W | ✅ | Super+Period, search and groups, types into notes and apps (docs/LANGUAGES.md) |
| 7.11 | Document viewer for Markdown / README | K M | ✅ | Reader: formatted view, contents, find, links, live reload (docs/APPS.md) |

## 8. Compatibility and performance
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 8.1 | Open any installed Wayland app | K | ✅ | wl_shm, linear-dmabuf (Vulkan/EGL) and X11 apps work: kitty, Dolphin, glxgears, vkcube on the RTX, Blender 5.3 (fullscreen, GL viewport) |
| 8.2 | X11 apps through Xwayland | K W | ✅ | Xwayland with a glass X window manager: windows, pixels, click translation, override-redirect menus, re-placement on move (Tk end-to-end test; glxgears runs) |
| 8.3 | linux-dmabuf zero-copy + direct scanout | K W | 🟡 | linux-dmabuf with LINEAR single-plane RGB formats, read back by the compositor (GPU-rendered Wayland clients now work). Not yet: tiled modifiers, zero-copy import, direct scanout |
| 8.4 | Pointer lock + relative motion (games, Blender viewport) | K W | ✅ | zwp_pointer_constraints (lock) + zwp_relative_pointer, raw device motion in the nested window and KMS backends |
| 8.5 | Unredirected fullscreen fast path | K W | ✅ | fullscreen window presented straight from its pixels: no wallpaper/glass/taskbar passes (CPU and GPU) |
| 8.6 | Idle inhibit (video, games) | K W | ✅ | zwp_idle_inhibit tracked (video/games); nothing blanks the screen yet |
| 8.7 | Presentation timing, frame pacing | K | ⬜ | |
| 8.8 | Adaptive sync / tearing | K W | ⬜ | needs KMS |
| 8.9 | Damage tracking, idle-frame skipping | K | ✅ | |
| 8.10 | GPU compositing with live glass | — | ✅ | |
| 8.11 | Game mode: suppress overlays and background work while fullscreen | W | ✅ | fullscreen: notifications held back, background polling paused, nothing composed |
| 8.12 | Hybrid GPU / render offload hints for launched apps | W K | ⬜ | |

## 9. Accessibility
| # | Feature | Src | Status | Note |
|---|---|---|---|---|
| 9.1 | Text size, high contrast, reduce motion, readable text | M W K | ✅ | |
| 9.2 | Screen reader | M W K | ⬜ | |
| 9.3 | Magnifier / zoom | M W K | ⬜ | |
| 9.4 | Sticky/slow/bounce keys, on-screen keyboard | M W K | ⬜ | |
| 9.5 | Colour filters / colour-blind modes | W M | ⬜ | |
| 9.6 | Captions, dictation | M W | ⬜ | |

## 10. Added in rounds 19–21 (not in the original KDE/macOS/Windows lists)
| # | Feature | Status | Note |
|---|---|---|---|
| 10.1 | Polkit authentication agent ("Authentication required") | ✅ | dialog + polkit's own helper checks the password; tested on a private bus with a fake polkitd (not against the real one) |
| 10.2 | Input methods (IBus / Fcitx) | 🟡 | text-input-v3, input-method-v2 and virtual-keyboard are offered to clients; the engine's candidate popup is not drawn yet; untested with a real engine |
| 10.3 | Screen sharing / recording | ⬜ | needs a capture protocol (wlr-screencopy or ext-image-copy-capture, not in smithay) and an xdg-desktop-portal ScreenCast backend over PipeWire |
| 10.4 | Bluetooth: pairing, devices, files; game controllers | ✅ | taskbar icon + pop-up, pairing agent, search, connect/trust/forget, battery, send/receive files (docs/BLUETOOTH.md; not tried with real devices); controller list and live tester, no rumble or remapping |
| 10.5 | Login screen: SDDM theme, greetd greeter, installer integration | 🟡 | theme rendered by the real SDDM greeter; installer plan unit-tested; full ISO build + VM boot not re-run |
| 10.6 | Settings search | ✅ | live index of every setting |
| 10.7 | Wallpaper pack, colour tint, solid-mode palettes | ✅ | |

| 10.8 | SSH manager | 🟡 | saved and configured computers, tabs with terminals, keys, this computer's server (docs/SSH.md; tested with stand-ins only) |
| 10.9 | Remote Desktop | 🟡 | Moonlight client, Sunshine host and pairing, Tailscale for other networks (docs/REMOTE_DESKTOP.md; tested with stand-ins only) |
| 10.10 | Networking settings and firewall | 🟡 | connection details and DNS, saved/hidden networks, WireGuard, hotspot, airplane mode, check; firewall scopes, open ports, blocked log (docs/NETWORKING.md, docs/FIREWALL.md; stand-ins only) |
