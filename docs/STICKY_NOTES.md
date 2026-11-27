# Sticky notes

Notes that sit on the desktop, above widgets and under windows, written in Markdown.

**Make one:** right-click the desktop → *New sticky note*, or press **Super+S**.

**Use it**
- Double-click the note (or its pencil) to edit; **Esc**, the check mark or a click elsewhere finishes.
- Drag the top strip to move it; drag the bottom-right corner to resize it; scroll long notes with the wheel.
- The round button in the top strip picks the paper colour (six papers, or *Glass* to match the desktop).
- Click a check box to tick it; click a link to open it.
- Right-click for edit, colour, copy text, duplicate, new note and delete. Deleting a note with text asks first.

**While editing** a toolbar offers bold, italic, strike-through, heading, bullet, check box, code and text colours.
Keys are the editor's (VS Code): Ctrl+B / Ctrl+I, Ctrl+Z / Ctrl+Y, Ctrl+C / X / V (a whole line when nothing is
selected), Alt+Up/Down move lines, Shift+Alt+Up/Down copy them, Ctrl+D selects the next occurrence, Ctrl+Alt+Up/Down
adds carets, Ctrl+Shift+K deletes a line, Ctrl+S saves. Enter continues lists and check boxes.

**Markdown** as in README files (headings, emphasis, lists, check boxes, quotes, code, tables, links, local pictures).
In notes a single line end starts a new line. **Colours:** `{red}text{/}`, `{#3af}text{/}`, or
`<span style="color:teal">text</span>`; names: red, orange, yellow, green, teal, blue, purple, pink, gray, white.

**Storage:** `~/.config/glass-desktop/notes.json`, written atomically; the previous version is `notes.json.bak`.
A file that cannot be read is renamed to `notes.json.broken-<time>` and reported, never overwritten.

**Limits:** notes show on every virtual desktop; the clipboard covers plain text (not X11 programs' clipboard); the
single-window demo (`glass-shell --demo`) pastes only what was copied from a note; no input-method composition in notes.
