# Round 36 — click to place the cursor; the file picker wherever a path is set

## Changes (code at commit 77ab149)
- Text boxes place the cursor where they are clicked, select by dragging and double click, and take the arrow, Home,
  End and Delete keys: apps, Settings and the desktop's own boxes, password boxes, installers, login and recovery.
  In the built-in Notes window a click places the cursor (it has no selection).
- The terminal reports the mouse to programs that ask: a click moves the cursor in Claude Code's prompt (Claude
  Studio) and in programs reached over SSH; Shift keeps the mouse for selecting.
- The file picker is offered wherever a file or folder path is set (table in docs/FILES.md).
- Fixed on the way: a long path replaced by a short one stayed scrolled out of view; Remote Desktop's password only
  took typing at its end; added wallpapers were not found on system-wide installations; the end-to-end tests wrote
  into the real data folder.

## Verification
Environment: this computer (Arch Linux, nested Nacre session), 2026-11-29.
- Full run, one test at a time, temporary settings, data and cache folders: 452 passed, 0 failed, 11 ignored
  (full-test.log). An earlier parallel run failed five compositor tests; they pass serially, as the README directs.
- Claude Code 2.1.332 with no network, an empty home and a made-up key: a click in its prompt, then a letter, gave
  `abcXdefgh`.
- Picker buttons were tested with a stand-in picker; Files' own picker modes have their existing tests.

## Screenshots (viewport as saved by the tests)
`claude-code-click.jpg`, `iso-1-image.jpg`, `iso-4-files.jpg`, `settings-vpn-choose.jpg`,
`task-manager-startup-choose.jpg`, `wallpaper-add-browse.jpg`.

## Not checked
- Clicking and browsing by hand in the installed session; a real picker window opened from a desktop button.
- Print's start page and Claude Studio's folder button were not looked at in a screenshot.
- No click test of its own for: Wi-Fi and hidden-network passwords, Bluetooth code, polkit password, font search,
  emoji search, the shortcut dialog.
- Login, recovery and installer screens on real hardware or in a virtual machine; images not rebuilt.
