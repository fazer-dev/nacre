# Round 28: the owner's feedback

Environment: Arch Linux, headless compositor sessions on the build machine; pictures are the compositor's own
framebuffer, not photographs of a screen.

## Why the new applications were "missing"
The copy being run (~/.local) predated them. The current build was installed with tools/install.sh.

## Files: double-click and dragging
- Dragging inside a window and double-click already worked with the current build (alone and with Glass run as a window
  on another desktop). Added: dragging to another Files window or application, and dropping files onto Files, the
  editors and the reader; a badge follows the pointer. Double-click time 400 → 500 ms.
- Checks: drag/e2e.log (real processes, real pointer events); Files, editor, reader and drag-name unit tests pass.
- Screenshots: drag/files-drag-inside.png, files-drag-between.png (taken before the badge was moved above the pointer),
  files-drag-editor-opened.png, nested-session.png.
- Not tested: dragging to or from non-Glass applications; between Glass and the host desktop is not bridged.

## Mouse back and forward buttons
- Settings/Task Manager pages, menus and pop-ups, Files, Photos, editors, installer; applications under the pointer
  get the buttons (docs/UX.md). The old installed copy's Files had no side-button handling.
- Checks (side-buttons/tests.log): real-session test with button codes, shell scenario, per-app tests. Not tried with
  a physical mouse here.

## Sticky notes are widgets
- Added from the widget gallery, placed on the grid, moved, resized and removed by the widget system; existing notes get
  a widget on first start (docs/STICKY_NOTES.md).
- Checks: notes-widgets/tests.log. Screenshots: notes-widgets/*.png (shell test renders and a headless session).
- Change from before: free placement is now grid placement, and notes are on the primary screen only.

## Calendar is local only
- Google sign-in, sync, their screens, tests and the network libraries are removed. Older calendar files still open.
- Checks: calendar-local/tests.log. Screenshots: calendar-local/*.png (rendered by the app's tests).

## Final verification
Full workspace run: 295 passed, 0 failed, 7 ignored (final/tests.log). Install, session, boot-entry and recovery
scripts pass (final/scripts.log). The build was installed to ~/.local. Not done: trying these on a physical screen with
a real mouse, non-Glass drag-and-drop partners, ISO rebuild.
