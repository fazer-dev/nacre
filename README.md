# Nacre

An original Linux desktop and application suite on Arch Linux, written in Rust. *(Formerly "Glass Desktop"; programs
are still named `glass-*` and settings stay in `~/.config/glass-desktop`.)*

## Run it
```sh
cargo build --release
tools/install.sh                      # into ~/.local (undo: tools/install.sh --uninstall)
~/.local/bin/glass-session            # the desktop in a window on your current one
```
On a computer installed from a Nacre image it is the login session. Keys: Super opens the start menu, Super+Space
searches, Super+. picks emoji; every shortcut can be changed in Settings → Keyboard → Shortcuts.

## Install it on a computer
Open the **ISO Creator** (or `tools/iso/build-iso.sh`) to make either a live installer or a flash writer that sets the
computer up at its first start. Both can encrypt with LUKS. Holding **Esc** while the installed computer starts opens
recovery. See [docs/ISO.md](docs/ISO.md) and [docs/BOOT.md](docs/BOOT.md).

## Documentation
| Topic | File |
| --- | --- |
| Interface and architecture | docs/UX.md, docs/ARCHITECTURE.md, docs/DEPENDENCIES.md |
| Files, apps, software, printing | docs/FILES.md, docs/APPS.md, docs/SOFTWARE.md, docs/PRINTING.md |
| Search, languages, calendar, notes | docs/SPOTLIGHT.md, docs/LANGUAGES.md, docs/CALENDAR.md, docs/STICKY_NOTES.md |
| Looks, widgets, sounds | docs/WALLPAPERS.md, docs/WIDGETS.md, docs/SOUNDS.md, docs/SOUND_STUDIO.md, docs/BRAND.md |
| Hardware and security | docs/GRAPHICS.md, docs/POWER.md, docs/BLUETOOTH.md, docs/DRIVES.md, docs/FIREWALL.md |
| Images, starting, signing in | docs/ISO.md, docs/BOOT.md, docs/LOGIN.md |

## Testing
`cargo test --release` (the desktop and compositor suites take several minutes; run them with `--test-threads=1`),
`tools/test_install.sh` and the other `tools/test_*.sh`, `tools/vm/recovery_vm.py` and `tools/iso/vmtest.py` (QEMU).
Release evidence is under `artifacts/releases/`, indexed in [artifacts/INDEX.md](artifacts/INDEX.md).
