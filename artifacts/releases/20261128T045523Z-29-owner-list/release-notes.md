# Round 29: the owner's list

Environment: Arch Linux; pictures are app test renders or headless compositor frames, not photographs of a screen.

## Typing into notes
- In the nested window typed keys never reached desktop notes. Both session kinds now use one key handler.
- Checks: notes-typing/e2e.log (nested session typing, shortcuts, kiosk, lock, application keys).

## Feedback app
- glass-feedback (docs/FEEDBACK.md). Checks: app test with the command line on the same file; install script.
- Screenshot feedback/130-feedback.png (rendered by the app's test).

## Window gaps
- Settings → Desktop & Taskbar → Windows: gap to screen edges, to the taskbar, between split windows; square corners.
  Open maximized and split windows follow changes. Split windows now line up with maximized ones.
- Checks: gap scenario, window-manager and first-milestone scenarios pass. Screenshot gaps/131-window-gaps.png.

## Hidden widgets are paused
- Widgets wholly behind solid windows are not drawn or sampled; the animated wallpaper pauses only when the desktop is
  entirely covered (it used to pause for any maximized or split window). Glass windows keep them visible.
- Checks: occlusion unit test, widget scenario, GPU-layer test, session tests for solid/see-through detection.
- Not measured: GPU use on the owner's machine.

## Time and day widget
- Large digits and the date, any installed or Google font, with or without a card (chosen when adding or from its menu).
- Fixed: the font picker's "On this computer" list showed only downloaded fonts (system fonts were dropped).
- Checks: clock scenario, font picker scenario, layout saving. Screenshots clock/*.png (test renders).

## Media controls and visualizers
- "Now playing" widget (cover, title, progress, previous / play / next) and a Visualizer widget with bars, mirrored
  bars, wave and ring styles; the keyboard's media keys work. Players are followed and sound captured only while a
  widget shows them (not hidden, covered, fullscreen or locked).
- Checks: audio analysis test; scenario with a stand-in player on a private bus and generated noise; one-second capture
  check on this machine (bytes counted only). Screenshot media/134-media-widgets.png (noise input).
- Not tested: a real player application; covers given as web addresses are not shown.

## Shortcut widgets and icons
- Shortcut widget for an application or web address with its own, or one of 60 built-in icons in 9 colours; name;
  card or bare. Files: *Change icon…* for folders and files (kept through renames and moves). Launcher and taskbar:
  *Change icon…* for applications.
- Checks: shortcut scenario, Files icon test, icon drawing and storage tests. Screenshots shortcuts/*.png (test renders).

## Screen blanking and laptop power
- In a session that runs the screen itself: dim, screen off (DPMS), optional lock, and sleep after idle times set
  separately for mains and battery; lid: sleep, screen off or nothing; videos keep the screen on; the waking key or
  click does nothing else. A Glass window on another desktop leaves power to that desktop.
- Checks: power scenario with the stand-in services; session test of waking input. Screenshots power/*.png.
- NOT tested: real screens being powered off (DPMS), real sleep, a real lid or laptop; this machine is a desktop.

## Shortcut settings
- Settings → Keyboard → Shortcuts lists all 53 system shortcuts; Change, Add, Off, Default, Restore all; conflicts move
  the keys and say so. One table now drives the display session and the nested window.
- Checks: table unit test, page scenario, session tests (rebinding from real keys, lock, kiosk, notes, app keys).
- Note: in the nested window your outer desktop keeps its own shortcuts (many Super combinations never arrive).

## Languages and emoji
- Chinese, Japanese, Korean, Arabic and Hebrew (right to left), Indic, Thai and other scripts draw with the system's
  Noto fonts; colour emoji, flags and joined emoji. Emoji picker (Super+Period) that types into notes and any
  application. Glass applications accept input-method text. The installer and ISO package lists add the CJK and emoji
  fonts.
- Checks: script/emoji drawing test, emoji list test, picker scenario, session test typing "ok 😀 中é" into the editor.
  Screenshots languages/*.png.
- Limits: caret placement inside joined Arabic or Indic words is approximate; no input-method engine was tested (its
  candidate window is not drawn); the interface itself is in English only.

## Software and updates
- New app **Software**: installed packages (filter, details, remove with a list of what goes), the Arch repositories,
  the AUR (build script shown before anything is built, in a terminal with paru/yay), Flatpak search/install/remove,
  and updates. New page **Settings → Software Updates** with an optional daily check.
- Checks: package library tests (stand-in computer), a read-only live check on this host (installed list, repository,
  AUR and Flatpak search, PKGBUILD fetch, update check), window scenario, settings page scenario, session launch,
  installer script test. Screenshots software/*.png (made-up package data).
- **Not tested:** an actual install, removal or update on a real system (nothing on this computer was changed).

## Printing
- New **Print** window with a sheet preview and the usual choices, Save as PDF, and **Settings → Printers** (default,
  per-printer settings, test page, pause, remove, queue, find and add). Print in Files, Reader, Markdown, Photos and
  the editor. Installer packages include CUPS and enable it.
- Checks: option/`lp` command tests, PDF writing checked with poppler, window scenarios against a stand-in print
  service, settings page scenario, session launch, app tests. Screenshots printing/*.png.
- **Not tested:** a real printer or CUPS service (neither is installed on this computer).

## Interface sounds
- 33 original sounds (generated by tools/make_sounds.py) for windows, menus, controls, desktops, lock, startup,
  notifications, files, emoji, volume and power. Settings → Sound: on/off, volume, hover and typing sounds, sample.
- Checks: pack and filtering test, playback command test with a stand-in player, desktop scenario (which sound for
  which action, silence when off). Screenshot sounds/158-sound-settings.png.
- **Not tested:** listening. Levels and click-free edges were measured; whether they are satisfying is untested.

## Wavy sliders and electric border
- Sliders wave while adjusted (Settings → Animations → Wavy sliders; off with Reduce motion). An electric border for
  chosen applications only (title-bar menu, or Settings → Windows with six colours).
- Checks: effect drawing test, scenario (wave moves, settles, switches off; border only on the chosen app; handed to
  the GPU renderer as four strips). Screenshots effects/*.png. GPU cost on real hardware not measured.

## Claude Studio
- A Glass version of the Anserin Claude panel, written from scratch: terminal running `claude`, edited files with diffs,
  commands, sessions, model/effort, context, plan limits and tasks.
- Checks: key and report tests, full window scenario around a stand-in `claude` (hooks and status line really run,
  including from a folder with a space and quote), session launch. Screenshots claude-studio/*.png (stand-in data).
- **Not tested:** the real `claude` command.

## Verification of the round
- Full run on a snapshot of round 29: 328 passed, 13 failed, 8 ignored. Twelve of the failures came from the snapshot
  using a separate build folder the session tests did not look in; re-run with the folder linked, all 12 passed. The
  thirteenth was real (a video wallpaper no longer paused behind a maximized window) and is fixed in round 30's
  wallpaper commit, where that scenario passes.
- Install, session, greeter, login-theme, boot-entry and recovery scripts pass.
