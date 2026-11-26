# Opening files, Photos, Image Viewer

## What opens what
| Kind | Default |
|---|---|
| Video, music and audio | VLC |
| Pictures, GIFs and other animations | Image Viewer |
| PDF, web pages, SVG | the web browser chosen in Settings (Firefox on the ISO) |
| Folders | Files |
| Text and code | an installed editor, else the browser |

Change it in **Settings → General → Default Apps** (browser, video, audio, pictures, PDF, text, archives). Choices are written to `~/.config/glass-mimeapps.list`; the shared `mimeapps.list` is only read. GLib programs in a Glass session read the same file (`XDG_CURRENT_DESKTOP=Glass`). Order: your choice, Glass's default above, other association files, then an installed application that declares the type.

Links and files opened by other programs through `xdg-open` inside a Glass session follow the same rules (`glass-shell open FILE…`).

## Open with (Files)
Right-click a file or folder, or press the Menu key / Shift+F10:
- **Open with …** (the default), then up to six applications that can open it (the default is ticked);
- **Another application…**: every installed application, searchable, used once;
- **Always open .ext files with…**: the same list, and it becomes the default for that type.

## Photos (`glass-photos`)
A grid of your Pictures, Downloads, Desktop, Documents, Videos and Home folders (those that exist), with sub-folders and thumbnails (cached; prepared in the background; GIFs are badged). Click a picture to view it. Arrows, Enter, Backspace and F5 work from the keyboard.

## Image Viewer (`glass-photos --view FILE`)
- Reads PNG/APNG, JPEG, GIF, WebP (also animated), BMP, TIFF, ICO, TGA, PNM, QOI; AVIF, HEIC, JPEG XL and others through `ffmpeg`, SVG through `rsvg-convert`, when installed.
- Photos taken sideways are turned using their metadata.
- Left/Right previous and next in the folder; wheel or +/− zoom at the pointer; drag to pan; double-click, 0 and 1 for fit and actual size; R rotate; I details; F or F11 full screen; Space play/pause; `,` and `.` step frames; Esc back.
- See-through parts show a checkerboard.
- Very long or large animations are shown smaller, or cut off, to stay within 512 MB (the details panel says so).

It never changes files: rotation is only on screen. There is no editing, deleting, printing, slideshow or video playback (video opens in VLC).

## Graphics usage in the taskbar
The status area shows **GPU nn%** (bar, side bar and top panel). Click it for the Task Manager's page for that adapter. Turn it off in **Settings → Desktop & Taskbar → Graphics usage**; off means nothing is measured. Sampled every 2 s in the background. With several adapters the busiest one that reports is shown. A sleeping adapter reads 0% and is not woken. NVIDIA needs `nvidia-smi`; AMD uses the kernel's `gpu_busy_percent`; drivers that report neither (most Intel and virtual adapters) show “—”. Red at 90% and above.
