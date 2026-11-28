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

## Spotlight (Super+Space)
- Applications, settings, actions, files and folders, words inside text files, sticky notes, calendar events, sums,
  unit conversions, emoji, web addresses and a web search, with a preview of files.
- Speed on this computer (generated tree of 300,400 files): index 103 ms, unchanged refresh 1 ms, a search 0.3-2.5 ms,
  saved index loads in 40 ms. Real home folders were not timed.
- Checks: engine tests (matching, index changes and reload, contents, conversions), desktop scenario, shortcut,
  settings-search and session keyboard tests. Screenshots spotlight/*.png (made-up files).

## Name and logo: Nacre
- The product is now **Nacre** (visible names, installer, ISO creator, login screen, session entry, boot loader id for
  new installs) with an original nautilus mark. Programs and the settings folder keep their `glass-*` names.
- Checks: logo drawing test, all application test crates (greeter default session follows the new name), install and
  login-theme scripts. brand/*.png. Trademark clearance not checked.
