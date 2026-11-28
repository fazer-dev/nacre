# Settings

## The tree
macOS-style: a grouped sidebar; pages with sub-pages list links to them and sub-pages have a back button.

- Wi-Fi & Network · Bluetooth
- Notifications · Sound
- **General** → About, Software, Date & Time, Default Apps, Reset (plus Startup apps and Task Manager)
- **Appearance** → Glass, Fonts, Icons, Animations
- Wallpaper
- **Desktop & Taskbar** → Widgets, Windows
- **Displays** → Graphics · Accessibility · Power & Battery
- Lock Screen · Privacy & Security · Users & Accounts
- Keyboard · Mouse & Touchpad · Game Controllers

## Adding a page
In `crates/glass-shell/src/settings_pages.rs`: add an id constant (the next number, bump `N_PAGES`), one line in `PAGES` (title, one-line description, icon, parent or `None`, the function that draws it) and, for a sidebar page, its id in `GROUPS`. The sidebar (it scrolls when long), the link on the parent page, the back button, search and keyboard navigation follow. A unit test fails if a page is unreachable or listed twice. Never renumber existing ids.

## Controls
Toggle for on/off; segmented buttons for up to four short exclusive choices; **drop-down** (`row_dropdown`, searchable when long) for longer or open-ended lists (resolution, refresh rate, browser, output device, lock timings, keyboard layouts and keys, virtual desktops, animation pack and effects, frame rate); slider for continuous values. The installer uses the same drop-down for time zone and language.

## Icons, animations, windows
- **Icons**: Default, Tinted (one colour on dark tiles; accent or chosen colour), Clear (white on glass), Dark. Applies to Glass's own icons, other apps' theme icons, Settings icons, taskbar, launcher, switcher, title bars and overview.
- **Animations**: packs Glass, Snappy, Bouncy, Calm, Slide, Minimal; window effect (from the taskbar, zoom, fade, slide, pop, none), speed, bounciness, taskbar hover (magnify, lift, glow, none), press feedback, reduce motion; live preview. Window *scaling* effects show with the GPU renderer; the CPU renderer shows fade and offset only.
- **Windows**: title bar height, button size, title text size, button side, corner radius, border, shadow, content padding. Apps that draw their own title bar (client-side decorations) are not affected.

## Maximized and split windows
*Desktop & Taskbar → Windows*: gaps to the screen edges, to the taskbar and between split windows (0–64 px), and
square corners for maximized and split windows. Windows already maximized or split move when these change.

## Shortcuts
*Keyboard → Shortcuts*: every system action with its keys. **Change** replaces them (press the new combination),
**Add** keeps the old ones too, **Off** removes them, **Default** restores one, **Restore all** restores everything. A
combination already in use moves to the new action. Plain letters need Super, Ctrl or Alt. Only switching text consoles
(Ctrl+Alt+F1…F12) is fixed.

## Displays in the nested window

When Nacre runs in a window on another desktop, **Displays** offers the common sizes that fit the host's monitor (choosing
the monitor's own size fills the screen) and frame rates up to the monitor's. This sets the window's size and how often it
is drawn; the monitor itself belongs to the host desktop. As on real screens, an unconfirmed change goes back by itself.
The choice is kept for the next start (`monitors` → `Nested window` in the settings file).
