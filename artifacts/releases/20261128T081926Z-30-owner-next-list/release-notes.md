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

## Starting a computer
- No wait and no boot menu text; the loading screen is the mark with a small bar (Plymouth theme).
- **Hold Esc** while starting for recovery: disk utility (partition editor), password reset, erasing the computer
  (type ERASE), an Arch terminal inside the installed system, or carry on. Also a "Nacre Recovery" boot-menu entry and
  a text menu if no screen can be drawn. recovery/*.png
- A flashed or erased computer's first start writes hello stroke by stroke in 15 languages, then asks language,
  keyboard, time zone, account and appearance, restarts and shows the login screen.

## Installing
- Hello screen, language and keyboard, whole disk or chosen partitions (with a partition editor), optional LUKS
  encryption, account, options (drivers detected, firewall, graphics, games), review. installer/*.png
- The flash writer asks for no account; setup happens at the first start. On encrypted computers the keyboard that
  types the passphrase is not changed by later setup.

## ISO Creator (installed by default)
- Live installer or flash writer; offline images; apps to add or leave out; packages, AUR packages, package files,
  Flatpak apps; install defaults; folders of files for new users and for the system; own desktop settings. Builds
  without the administrator password where archiso allows. iso-creator/*.png

## Firewall
- ufw rules, defaults and on/off; other protections; known package problems (arch-audit). Installed on, with AppArmor
  and kernel hardening. firewall/*.png

## Sound Studio (from Settings → Sound only)
- Per-sound switches, own packs with a small sound designer or sound files, export and import. sound-studio/*.png

## External drives
- Asks before mounting (with "always for this drive"), or opens/mounts/ignores as set; eject, unmount, warnings when
  pulled out in use; Settings → Drives. drives/*.png

## Displays
- Night light with warmth and hours; chosen resolution and refresh rate are remembered, with a keep-or-revert
  countdown. (Resolution, refresh rate, scale, arrangement and adaptive sync existed.)

## Spacing and overlap
- An automatic check finds writing drawn over other writing or under controls, or cut off, on every Settings page and
  desktop pop-up at three screen sizes and in application screenshots. Fixed: cramped segmented buttons, row
  descriptions running under drop-downs.

## Fixed while testing images in a virtual machine
- The live installer ran without administrator rights; the live medium had no package mirrors and no signing keys; the
  step that silenced GRUB broke its menu script; the final unmount failed; the login screen was black (the theme did
  not ask for the Qt 6 greeter); holding Esc missed a USB keyboard that appeared late.
- Found by the offline and flash tests: Arch no longer ships `broadcom-wl` (installs on such computers would have
  failed; now the DKMS driver), offline package listing, and boot menu names.

- Booting the finished images showed the live installer stuck full screen on black: leaving full screen was undone by
  a late full-size frame. Fixed in the desktop and installer.

## Images
`build/iso/release/`: `nacre-<date>-x86_64.iso` (live installer) and `nacre-flash-<date>-x86_64.iso` (flash writer),
built from the final code without the test serial console. Each was booted in a virtual machine up to the installer
(the live one shows it as a window on the desktop, vm/live-desktop-installer.png). They were not installed from; the
installs in the table below used the same code built with the serial console.

## Verification
Full run on the final code: 388 tests passed, 9 ignored, 1 failed only because the run muted sound output (passes on
its own). All `tools/test_*.sh` scripts pass; `tools/vm/recovery_vm.py` 8/8. Virtual machines (QEMU/KVM), driven by
keyboard through install, first start, login screen, desktop and recovery (vm/results.txt, vm/*.png):

| Image and machine | Result |
| --- | --- |
| Offline live image with extra apps, one app left out, files and defaults; no network; UEFI | 22/22 |
| Flash image, encrypted, first-start setup; UEFI | 22/23, the one miss was the test not pressing Esc; rerun 9/9 |
| Offline live image, encrypted; BIOS | 19/19 |
| Quiet start without serial console: loading screen, passphrase box, login screen | seen (vm/quiet-*.png) |

The flash run installed from the online mirrors. Earlier online live installs found most of the faults above; the
live image's online install was not rerun as a whole on the finished code. Changes after the runs in the table: keeping the passphrase's
keyboard layout during first-start setup and the Broadcom driver (unit tests only), and the full-screen fix (fullscreen
tests, and the live image booted).

## Not tested
- Any physical computer: real firmware, USB sticks, Wi-Fi, graphics cards, laptops (lid, battery, backlight), Secure
  Boot (not supported: turn it off), dual boot beside another system, chosen-partition installs in a VM.
- AUR packages, package files, Flatpak apps and the games option inside an image (options and files are checked;
  none were installed in a VM). Installing with a non-US keyboard.
- Recovery's disk changes, password reset and erase on a real installed system (done against a stand-in in a VM).
- The firewall app against real ufw (the install's firewall was seen active); drives with real udisks; the night
  light on a real screen; Sound Studio sounds judged by ear.
- Esc on a real keyboard. A held key was imitated by repeating it.
