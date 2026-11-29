# Files

Glass's file manager (`glass-files`). It acts on real files, as you.

## What it does
| Area | Details |
|---|---|
| Browsing | tabs, back/forward/up, breadcrumbs or a typed path (Ctrl+L, Tab completes), pinned folders, details or icon view with thumbnails, sorting, hidden files, preview pane |
| Selecting | click, Ctrl/Shift-click, selection rectangle (drag from beside the names, or from empty space), keyboard |
| Opening | default application, Open with, "Always open … with", run programs and `.desktop` launchers after asking, terminal here |
| Changing | new folder / text file / script, rename (several at once, numbered), cut, copy, paste, paste into folder, duplicate, make link, drag and drop (within a window, between Files windows, and to or from applications that accept files; Ctrl copies), permissions, Undo |
| Safety | nothing is overwritten without asking (Replace, Merge, Skip, Keep both, Cancel; "do this for all"); copies are written beside the target and renamed into place; a stopped copy leaves no half files; your home folder, `/` and system folders cannot be moved or trashed |
| Sorting | **Sort by** at the right of the command bar: name, size, type or date, ascending or descending (also by clicking a column heading) |
| Properties | right-click → Properties (Alt+Enter): **General** (rename, size and size on disk, contents, type, location, created/modified/opened/changed, disk and free space, opens with, copy path), **Permissions** (read/write/run for owner, group and others, set-ID and sticky bits, change group, allow as program, apply to everything inside a folder), **Open With** (choose the default application), **Checksums** (MD5, SHA-1, SHA-256, SHA-512; paste one to compare). Not there: changing the owner (needs administrator rights), ACLs, extended attributes, custom icons and tags |
| Trash | the freedesktop.org Trash (shared with other desktops), also on other drives; restore (asks if something is in the way), delete for good, empty |
| Archives | unpack zip, 7z, rar, tar (gz, bz2, xz, zst, lz4), iso, cab, deb, rpm and single compressed files, with passwords; always into a new folder; pack to zip, tar.gz, tar.xz, tar.zst or 7z |
| Search | typing filters the folder; Enter searches the folders below; "Show in folder" |
| Bluetooth | send files to paired phones and computers (docs/BLUETOOTH.md) |
| Drives | data disks and sticks in the sidebar: open (mounts), unmount, eject (removable only) |
| Clipboard | files copied here paste in other file managers and the other way round (`text/uri-list`, GNOME and KDE cut markers) |

Long operations run in the background with a progress card and a Stop button.

## Keys
Arrows, PageUp/Down, Home/End (Shift extends), Space toggles · Enter open, Ctrl+Enter in a new tab, Alt+Enter properties ·
Backspace or Alt+Up up, Alt+Left/Right back/forward · type to filter, Ctrl+F search · Ctrl+C/X/V, Ctrl+Shift+C copy path,
Ctrl+Z undo · Del to Trash (asks first), Shift+Del for good (asks first) · F2 rename · Ctrl+Shift+N new folder · Ctrl+T/W tab, Ctrl+Tab switch,
Ctrl+N window · Ctrl+1/2 view · Ctrl+H hidden · Alt+P preview · F4 terminal · F5 refresh · Menu or Shift+F10 menu.
Middle click opens a folder in a new tab.

## Command line
`glass-files [DIR…]`, `glass-files FILE…` (shows it selected), `--select PATH…`, `--properties PATH`, `trash:`,
`--dbus-service` (other applications' "Show in folder", see below). `GLASS_FILES_OPENER` sends every open to one program.

## Firefox and other programs
In a Glass session on a real display, Files is the file manager other programs see:
- **Show in folder** (Firefox downloads, chat apps, editors) calls `org.freedesktop.FileManager1`; the session runs
  `glass-files --dbus-service` for it, which opens a window with the files selected (`ShowItems`, `ShowFolders`,
  `ShowItemProperties`).
- **Opening a folder** (`xdg-open`, "Open containing folder") uses Files: at session start Glass writes
  `inode/directory=glass-files.desktop` to `~/.config/glass-mimeapps.list` unless you chose something else. Only Glass
  reads that file, so Dolphin, Nautilus and the like stay the default in their own desktops.
- On the Glass ISO and installed system a D-Bus service file also starts it on demand. A `~/.local` install adds no such
  file, because it would take over from the host desktop's file manager.

The session also updates the D-Bus/systemd activation environment, so portals and other services started on demand
appear on the Glass displays; the variables are unset again when the session ends.

Checked with Firefox 160 (`nsIFile.reveal()`, what "Show in folder" runs) and `gio open` on a private session bus in a
headless Glass session; not yet by clicking in a real login session.

## Needs
`bsdtar` (libarchive) for archives, `7z` for password-protected ones, `unrar` is optional (libarchive reads most rar
files), `udisksctl` (udisks2) for drives, `zstd`/`xz`/`gzip` for single files.

## Not there
Network locations (SMB, SFTP, MTP phones), tags, per-folder view settings, editing archives in place, split view. Passwords for 7-Zip extraction are passed on the
command line of `7z`/`bsdtar`, so other programs running as you could read them while unpacking.

## Tests
`cargo test -p glass-files` (temporary home, Trash and settings). The system clipboard test needs a Wayland session:
```
cargo test -p glass-files --test files --no-run
dbus-run-session -- glass-session --headless --seconds 10 --spawn <that test binary> --exact system_clipboard_round_trip --ignored
```

## Icons
Right-click a folder or file → **Change icon…**: 60 icons in 9 colours, or *Default*. Choices are kept in
`~/.config/glass-desktop/icons.json` and follow renames and moves made in Files. Applications: right-click one in the
launcher or taskbar → **Change icon…**.

## The file picker

Files is also the desktop's file chooser (`glass-files --pick open|save|folder`): the usual window with a bar that
answers. Only folders and files of the selected kind are shown; a double click or Enter chooses; saving over an existing
file asks for a second press; Escape cancels.

Wherever Nacre asks for a file or folder, it is offered:

| Where | What is chosen |
|---|---|
| Editor and Markdown Editor | Open, Open Folder, Save As (the typed-path list remains only if the picker cannot start) |
| Claude Studio | the working folder; Nacre's source folder |
| ISO Creator | the output folder, Nacre programs, package folder, home files, system files |
| Sound Studio, Cloud Sync | packs and sound files; the folders to sync |
| SSH, Print | the private key file; the file to print |
| Settings, Task Manager | a wallpaper picture or video; a VPN configuration file; a startup program or script |

Typing a path still works in the boxes. The desktop's own buttons need a session (the compositor tells the picker which
display to open on); the app-less `--demo` shell says so instead. The installers and recovery ask for no file paths.

For other programs a Nacre session runs `glass-files --portal`, the `org.freedesktop.impl.portal.FileChooser` backend
of `xdg-desktop-portal` (`glass-files.portal`, preferred in `glass-portals.conf`, GTK's dialog as fallback). The session
sets `GTK_USE_PORTAL=1` (Firefox and other GTK programs), `GDK_DEBUG=portals` and `QT_QPA_PLATFORMTHEME=xdgdesktopportal`
so that programs ask this way; Chromium does by itself. This applies to a **real Nacre session**. In the nested window,
programs share the host desktop's message bus and portal, so the host's setup decides which dialog they show.
