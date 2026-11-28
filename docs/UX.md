# Glass desktop: UX principles and customization

Goal: as approachable as a Chromebook, with the depth of macOS and Linux. Glass is **not** a ChromeOS look-alike:
it has its own layout, material (liquid glass with real refraction) and interaction model.

## Principles
1. **One obvious way in.** The dock holds the launcher and your apps; the launcher searches everything. No hidden gestures, no hot corners to discover.
2. **Everything is reachable by keyboard.** Tab/Space/Enter on every control, arrows in the launcher, Files and Notes. The mouse is never required.
3. **Calm motion.** Springs keep interrupted animations smooth (no snapping); *Reduce motion* turns all of it off instantly.
4. **Glass carries hierarchy, not decoration.** Frontmost surfaces are brighter, lower ones dimmer; refraction appears at edges only, so content stays readable. *Opaque mode* and *High contrast* switch the effects off for legibility.
5. **Power is a layer, not a wall.** Real Wayland applications run in glass windows (terminals, browsers, editors); the built-in apps stay small and fast.
6. **Customization is safe and reversible.** Every setting is live, persisted automatically, and has a one-click preset path back to the defaults.
7. **Say what happened.** Notifications confirm saves and explain refusals ("Notes has unsaved changes. Save first.").

## What you can customize today (Settings, saved to `~/.config/glass-desktop/settings.json`)
| Page | Options |
|---|---|
| Wi-Fi & Network / Bluetooth / Sound / Power & Battery | Wi-Fi networks and passwords, Bluetooth devices, volume + output device, battery/brightness, Lock / Sleep / Restart / Shut down (two clicks) |
| General | About, 12/24-hour clock, show date, **default web browser** (used for every link in the session), reset |
| Appearance | **Mode** Light / Dark / Auto; dark palette Midnight / Graphite / Ink / Twilight; light palette Daylight / Paper / Mist / Blush; **wallpaper** Silk / Aurora / Solid; accent colour; opaque windows; **window frame**: corner radius, border strength, content padding |
| Glass | Style presets (Liquid / Crystal / Frosted / Dark), clarity, frost, vibrancy, tint, refraction, dispersion, bezel, specular, light direction, depth, readable text, live preview |
| Desktop & Taskbar | Taskbar position (bottom / left / top / right), icon size |
| Notifications / Accessibility | Do not disturb, test notification; text size, high contrast, reduce motion |
| Software | Installed applications with Pin to taskbar / Unpin |

Right-click a taskbar icon or a launcher tile to pin or unpin it. Hover a window's maximize button for the snap-layout flyout (halves, thirds, 2/3 + 1/3, quarters, ...).

## Mac and Windows conveniences
Alt+Tab switcher · Super (tap) launcher · Super+arrows snap/maximize/restore · Super+D/E/I/A/N/L · Super+S new sticky note · drag a window to an edge or corner to snap (top = maximize) · click the clock for the calendar and notification centre · right-click the desktop, a title bar or a taskbar icon for menus · type a sum or a web address in the launcher · volume/brightness keys show a pop-up · window buttons can be on the left (macOS) or right (Windows) · the taskbar can auto-hide.

## Shortcuts
Every system shortcut can be changed in **Settings → Keyboard → Shortcuts** (the list below shows the usual keys). A
Glass window on another desktop only receives the keys that desktop does not keep for itself.

With no application focused: `F1` launcher · `F2` dock · `F3` switch window · `F4` Quick Settings (while an application has the keyboard these keys, `Ctrl+W` and `Alt+arrows` go to it; use `Super`, `Super+T`, `Alt+Tab`, `Super+A`, `Alt+F4` and `Super+Alt+(Shift+)arrows`) · `Alt+F9` minimize · `Alt+F10` maximize/restore · `Ctrl+W` close · `Alt+arrows` move · `Alt+Shift+arrows` resize · `Esc` close panel / clear focus · `Tab` move focus · `Space`/`Enter` activate · `Ctrl+S` save note · `F12` screenshot (window modes).
Launcher: type to search, arrow keys to move, `Enter` to open. Files: arrows, `Enter` opens, `Backspace` goes up.

## Mouse back and forward buttons
| Where | Back / forward |
|---|---|
| Settings, Task Manager | previous / next page (Settings goes up a level when there is no history; Back first clears a search) |
| Menus, launcher, Quick Settings, overview, widget editing | Back closes them |
| Files | folders visited (Back first closes a menu or dialog) |
| Photos | out of a picture and up the folders, and back again |
| Editor, Markdown Editor | places the cursor jumped from (also Alt+Left / Alt+Right) |
| Reader, Calendar | previous / next document or period |
| Installer | the Back button |
| Web browsers and other applications | passed to them |

## Not built yet (honest list)
Light theme and custom wallpapers; panel/top-bar customization; window snapping/tiling and virtual desktops; global search of files; clipboard history; notification center; icon themes for installed apps; touch and gesture support; multi-monitor.
