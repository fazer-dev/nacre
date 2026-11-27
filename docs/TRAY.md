# System tray

Programs' tray icons sit on the taskbar (or top panel) before Wi-Fi, sound and the clock.

## Protocols
| Protocol | Used by | Provided by |
|---|---|---|
| StatusNotifierItem + `org.kde.StatusNotifierWatcher` | Electron (Vesktop, Discord), Qt/KDE | the shell (`tray.rs`) |
| Ayatana / libappindicator form of the same | nm-applet, many GTK programs | the shell |
| `com.canonical.dbusmenu` menus | both of the above | the shell |
| X11 System Tray / XEmbed | Wine and Proton programs, old X11 programs, GTK `StatusIcon` | the compositor (`xtray.rs`) on Glass's Xwayland |

## Using it
- Left click: the program's action, or its menu if that is all it offers. Right click: menu. Middle click and the wheel are
  passed on. Escape or a click elsewhere closes a menu.
- Idle (`Passive`) icons and any beyond six wait behind the chevron. An icon asking for attention gets a red dot.
- Resting the pointer shows the program's tooltip (or its name).
- Menus support check boxes, radio buttons, greyed entries, separators and submenus (they unfold in place).

The tray exists in real Glass sessions (`GLASS_NO_TRAY=1` turns it off). A nested Glass window does not take over the
host desktop's tray. Limits: 40 icons, 8 per program, 300 menu entries; a program that does not answer within 3 seconds
is skipped, and the desktop never waits for it.

## Tested
- A private bus with stand-ins for both StatusNotifierItem forms: `cargo test -p glass-shell --lib tray`.
- Vesktop 1.6.5 (icon, name, menu, Quit) and a libappindicator program (menu, submenu, activation) on a private bus, with
  Vesktop given no network: `tray_with_real_programs` (ignored; `GLASS_TRAY_LIVE=<dir>` with a `run.sh` that starts the
  programs inside `glass-session --headless`).
- XEmbed with a GTK 3 `StatusIcon` through Xwayland: `cargo test -p glass-compositor --test e2e old_x11`.

Not tested: Wine/Proton tray icons, Discord's official client, Qt programs. Not done: XEmbed balloon messages, tray
menus' icons and keyboard navigation.
