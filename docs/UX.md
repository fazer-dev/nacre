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
| Appearance | Opaque mode, reduce motion, glass blur, accent colour (4), dock icon size, dock position (bottom / left) |
| Notifications | Do not disturb, test notification |
| Accessibility | Text size (small / normal / large), high contrast |
| Glass | Style presets (Clear / Frosted / Dark), refraction, chromatic aberration, glass opacity, bezel width, specular highlight, light direction, live preview |
| Network / Sound / Bluetooth / Power | Wi-Fi networks and passwords, volume + output device, Bluetooth devices, battery/brightness, Lock / Sleep / Restart / Shut down (two clicks) |

## Shortcuts
`F1` launcher · `F2` dock · `F3`/`Alt+Tab` switch window · `F4` Quick Settings · `Alt+F9` minimize · `Alt+F10` maximize/restore · `Ctrl+W` close · `Alt+arrows` move · `Alt+Shift+arrows` resize · `Esc` close panel / clear focus · `Tab` move focus · `Space`/`Enter` activate · `Ctrl+S` save note · `F12` screenshot (window modes).
Launcher: type to search, arrow keys to move, `Enter` to open. Files: arrows, `Enter` opens, `Backspace` goes up.

## Not built yet (honest list)
Light theme and custom wallpapers; panel/top-bar customization; window snapping/tiling and virtual desktops; global search of files; clipboard history; notification center; icon themes for installed apps; touch and gesture support; multi-monitor.
