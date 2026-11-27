# Round 27: sticky notes, Markdown reader, editor, calendar, Files, graphics

Environment: Arch Linux 7.3.5-arch1-1, NVIDIA RTX 3060 host; captures are 1280x800 renders of the shell's own
framebuffer (headless test harness and headless compositor), not photographs of a physical screen.
Git revision: the commit that adds each section.

## Sticky notes
- Markdown sticky notes with text colours on the desktop (docs/STICKY_NOTES.md).
- Checks (sticky-notes/tests.log, sticky-notes/session-e2e.log): shell scenario for create/type/format/tick/move/resize/
  colour/delete/persist/lock; GPU-layer check; real-session end-to-end with xkb key codes and wl-copy/wl-paste.
- Screenshots: sticky-notes/70-sticky-editing.png, 71-sticky-notes.png, sticky-note-session.png.
- Not tested: on a physical display session; input methods; the full regression run (done at the end of the round).

## Markdown reader (glass-reader)
- Formatted README view with contents, find, links, copy, zoom, live reload; default for Markdown and README (docs/APPS.md).
- Checks (reader/tests.log, reader/session-e2e.log): 3 app tests, glass-ui tests, install script, real process in the
  headless compositor (open, wheel, Ctrl+F, Ctrl+W).
- Screenshots: reader/8*.png (rendered by the app's tests), reader/reader-session*.png (in the compositor).

## Editor (glass-editor)
- Tabs, tree, quick open, command palette, find/replace, search in files, multi-cursor, highlighting, VS Code keys,
  safe saving and unsaved-text recovery; default for text and code (docs/EDITOR.md).
- Desktop change: Ctrl+W, F1-F4 and Alt+arrows now go to the focused application.
- Found and fixed while testing: a crash with a tab wider than the tab strip; a crash from stale wrapped rows after an
  edit (found by random input); typing over a selection needing two undos; Python not indenting after ':'.
- Checks (editor/tests.log, editor/session-e2e.log). Screenshots: editor/9*.png, 10*.png (app tests),
  editor/editor-session*.png (headless compositor).
- Known defects: CJK characters draw as boxes (no CJK font loaded).

## Calendar (glass-calendar)
- Month/week/day, local and repeating events, two-way Google Calendar sync with OAuth (PKCE, loopback) (docs/CALENDAR.md).
- Checks (calendar/tests.log): sync engine against a stand-in Google; interface tests including random input;
  one credential-free request to the real Google API (TLS and refusals); real process in the headless compositor.
- Screenshots: calendar/11*.png, 120*.png (app tests), calendar/calendar-session*.png.
- NOT tested: a real Google account (needs the owner's project and sign-in).

## Fixes
- Settings drop-downs (including animation packs and styles), the font picker, "add a picture", the screen-sharing
  question, the about-to-lock warning and the administrator password prompt were not drawn in GPU sessions (outside
  any layer). Now layered; the GPU-layer test covers each and checks that choosing from the lists changes settings.
- Long sessions: the compositor's protocol log is bounded; Photos keeps at most 1500 thumbnails; glass-start restarts a
  crashed desktop (at most three times in ten minutes, software renderer after an early crash).
- Checks: fixes/full-suite-before-fixes.log (whole workspace, 285 passed, 0 failed, before these fixes),
  GPU-layer test after them, fixes/glass-start.log, fixes/soak.log (240 clients).

## Files (requested)
- "Sort by" button that stays in narrow windows; confirmation before moving to the Trash; Properties window with
  General, Permissions, Open With and Checksums tabs (docs/FILES.md).
- Checks: files/tests.log. Screenshots: files/*.png (permission views are left out: they show account names).

## Markdown Editor (requested)
- glass-markdown: toolbar, live preview, Write/Split/Preview; offered for .md under "Open with" in Files.
- Checks: app test (formatting, preview, saving, narrow windows), markdown-editor/e2e.log (real process in the headless
  compositor), markdown-editor/install.log. Screenshots: markdown-editor/*.png.

## Graphics settings
- New Settings page: cards, driver and gaming checks, NVIDIA Settings (docs/GRAPHICS.md).
- Checks: unit tests with a stand-in computer, a page test, graphics/this-computer.log (read-only report of this host).
- Screenshot graphics/75-graphics.png shows made-up data from the test. THE FINALS not tested.

## Installer graphics and safe boot entry
- Review page: graphics detected or chosen; optional gaming set. ISO menus get a "safe graphics" entry.
- Checks: installer unit tests, tools/test_boot_entries.sh against archiso's menus (installer/boot-entries.log),
  all added package names found in the host's package database, a printed plan (installer/plan-nvidia-gaming.txt).
- Screenshot installer/installer-review.png: test render (no disk selected), placed on a dark background.
- Not tested: a real installation or ISO boot with these choices; AMD, Intel and hybrid hardware.

## Final verification
- Full workspace run: 294 passed, 1 failed, 7 ignored. The failure was real: since the drop-down fix above, the red
  "Sharing your screen" pill with Stop was drawn only while the permission question was open, so it vanished once
  sharing was allowed. Fixed (own GPU layer); that test and the GPU-layer test then passed. The rest of the workspace
  was not re-run after this one-file drawing fix.
- Scripts (final/scripts.log): install, glass-start, boot entries, greeter, SDDM theme, session install, recovery: pass.
- Screenshot final/57-share-indicator.png (shell test render).
- Not done: ISO rebuild and boot (needs administrator rights), a login on a physical display, a real Google account,
  THE FINALS.
