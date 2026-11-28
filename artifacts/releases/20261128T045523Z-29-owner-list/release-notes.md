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
