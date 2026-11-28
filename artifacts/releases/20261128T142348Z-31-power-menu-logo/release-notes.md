# Round 31 — a power menu in the status area; a black-and-white loading logo

## What changed
- **Power button** at the end of the taskbar's status area (all bar styles and positions). It is part of the status
  area, not a pinned app. Its menu: Lock, Log out, Sleep, Hibernate, Restart, Restart to firmware, Shut down.
  - Hibernate is listed only when the system says it can hibernate; Restart to firmware only on a UEFI start.
  - Log out, Restart, Restart to firmware and Shut down need a second press (forgotten after 5 s).
  - Arrow keys and Enter work; Escape or a click elsewhere closes it.
  - Settings > Taskbar > "Show on the taskbar" > Power button switches it off.
  - The Power button inside Quick Settings is still there.
- **Loading screens**: the logo is plain white (dark text colour on the installer's light theme), with no tile behind
  it: boot, recovery start and waiting screens, and the install progress page. The recovery waiting screen is now plain
  black like the others. The coloured mark stays on the start button, app headers, About and the welcome/done pages.

## Screenshots
- `power-menu.png`, `power-menu-bar-styles.png` — drawn by the shell's test with stand-in system services.
- `loading-screen.png` — the recovery/start loading screen as drawn by the program.

## Verification
- Shell tests: 97 passed, 2 ignored (includes the new power menu test, the layout check and the milestone scenario).
- Compositor end-to-end tests: 48 passed, 1 ignored.
- glass-ui, glass-installer and glass-recovery tests passed (the glass-ui sound test fails only with sounds muted for
  the run; it passes with them on).
- `tools/vm/recovery_vm.py`: all checks passed.
- Live and flash images rebuilt (SHA256SUMS beside them); each booted in a virtual machine to the installer (3/3).
  `boot-loading-screen-live-image.png` is that live image's boot screen in the virtual machine.
- Installed to `~/.local`.

## Not tested
- Real suspend, hibernate, restart, firmware restart and shut down: the tests only check which command is asked for.
- The power menu in the nested window by hand, and on physical hardware.
- A full installation from the rebuilt images (only the boot to the installer).

## Seen, not changed
- The live image shows a few lines of console text for about two seconds between the loading screen and the desktop.
