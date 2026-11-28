# Round 30: the owner's next list

## Taskbar under the user's control
- Settings, Notes and Task Manager are ordinary pins (older settings are migrated once). Drag to reorder, drag off the
  bar to unpin, menus to pin/unpin/move, and a Taskbar settings card to arrange pins and hide the start button, clock,
  status icons, tray icons and show-desktop button.
- Checks: settings migration test, scenario taskbar/*.png, the existing taskbar, tray, hover and main scenarios.

## Wallpapers
- 347 generated wallpapers in 16 families (computed for the exact screen, nothing stored) beside the 52 shipped
  pictures. New default **Tide, First Light**; installations still on the old default move to it once.
- Fixed: a chosen picture wallpaper was turned into a plain colour at the next start; the video wallpaper never paused
  behind a maximized window.
- Checks: every generated wallpaper renders, is opaque, differs from the others (render test); settings migration;
  wallpaper picker/animation scenario. wallpapers/*.jpg.
