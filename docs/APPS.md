# Opening files, Photos, Image Viewer

## What opens what
| Kind | Default |
|---|---|
| Video, music and audio | VLC |
| Pictures, GIFs and other animations | Image Viewer |
| PDF, web pages, SVG | the web browser chosen in Settings (Firefox on the ISO) |
| Folders | Files |
| Markdown and README files | Reader (formatted); Markdown Editor under *Open with* |
| Text and code | Glass Editor, else an installed editor, else the browser |

Change it in **Settings → General → Default Apps** (browser, video, audio, pictures, PDF, Markdown, text, archives). Choices are written to `~/.config/glass-mimeapps.list`; the shared `mimeapps.list` is only read. GLib programs in a Glass session read the same file (`XDG_CURRENT_DESKTOP=Glass`). Order: your choice, Glass's default above, other association files, then an installed application that declares the type.

Links and files opened by other programs through `xdg-open` inside a Glass session follow the same rules (`glass-shell open FILE…`).

## Open with (Files)
Right-click a file or folder, or press the Menu key / Shift+F10:
- **Open with …** (the default), then up to five other applications that can open it;
- **Open with another application…**: every installed application, searchable, used once;
- **Always open .ext files with…**: the same list, and it becomes the default for that type.

The file manager itself is described in docs/FILES.md.

## Markdown Editor (`glass-markdown FILE…`)
A separate app for writing Markdown: formatting toolbar (bold, italic, strike, heading, lists, check box, quote, code,
link, table, text colours), live preview beside the text, and Write / Split / Preview views (**Ctrl+Shift+V**).
**Ctrl+B** bold, **Ctrl+I** italic, **Ctrl+Shift+B** side bar; everything else is the Editor's (docs/EDITOR.md),
including safe saving and recovery of unsaved text. Tick check boxes in the preview. In Files: right-click a `.md`
file → **Open with Markdown Editor** (or *Always open .md files with…*); the Reader stays the default for reading.

## Calendar
`glass-calendar`: events kept on this computer (docs/CALENDAR.md).
`glass-feedback`: write down what needs fixing; the list is a file that can be worked through later (docs/FEEDBACK.md).

## Editor
Text and code open in Glass Editor (docs/EDITOR.md).

## Reader (`glass-reader FILE…`)
Shows Markdown formatted, the way a README is meant to be read: headings, emphasis, lists and check boxes, tables,
code, quotes, local pictures, the little HTML READMEs use, and text colours (docs/STICKY_NOTES.md). Files named
`README` with no ending open here too.
- A contents list (Ctrl+B), find (Ctrl+F, Enter / Shift+Enter), text size (Ctrl +/−/0 or Ctrl+wheel), light and dark.
- Links to headings and other Markdown files stay in the window (Alt+Left/Right or the arrows go back and forward);
  web and mail links open in the browser; other files open in their application. Programs, scripts marked
  executable, `.desktop` files and unusual link kinds are **not** opened.
- Hover a code block to copy it; Ctrl+C copies the whole document; Ctrl+E opens it in the editor.
- Reloads when the file changes. It never writes to the file.

Limits: remote pictures are not downloaded (their text is shown); no text selection with the mouse; no printing;
files over 8 MB are refused and very long documents are cut after the renderer's limit.

## Photos (`glass-photos`)
A grid of your Pictures, Downloads, Desktop, Documents, Videos and Home folders (those that exist), with sub-folders and thumbnails (cached; prepared in the background; GIFs are badged). Click a picture to view it. Arrows, Enter, Backspace and F5 work from the keyboard.

## Image Viewer (`glass-photos --view FILE`)
- Reads PNG/APNG, JPEG, GIF, WebP (also animated), BMP, TIFF, ICO, TGA, PNM, QOI; AVIF, HEIC, JPEG XL and others through `ffmpeg`, SVG through `rsvg-convert`, when installed.
- Photos taken sideways are turned using their metadata.
- Left/Right previous and next in the folder; wheel or +/− zoom at the pointer; drag to pan; double-click, 0 and 1 for fit and actual size; R rotate; I details; F or F11 full screen; Space play/pause; `,` and `.` step frames; Esc back.
- See-through parts show a checkerboard.
- Very long or large animations are shown smaller, or cut off, to stay within 512 MB (the details panel says so).

It never changes files: rotation is only on screen. There is no editing, deleting, printing, slideshow or video playback (video opens in VLC).
