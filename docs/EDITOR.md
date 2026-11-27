# Editor (`glass-editor`)

A small code and text editor that keeps the keys of VS Code and leaves out the rest: no extensions, no accounts,
no telemetry, no language servers. It is the default for text and code files in Glass.

`glass-editor [FILE[:LINE[:COLUMN]]…] [FOLDER]`

## What is in it
Tabs · a file tree (new, rename, move to Trash) · quick open (**Ctrl+P**) · a command palette (**Ctrl+Shift+P** or
**F1**) that lists everything with its key · find and replace with case, whole-word and regular expressions · search
in files · multiple cursors · syntax colouring (Rust, Python, JavaScript, TypeScript, C/C++, Java/Kotlin/C#, Go,
Lua, shell, SQL, JSON, TOML, YAML, config files, HTML/XML, CSS, Markdown) · bracket matching · word wrap · light and
dark from the Glass settings.

## Keys
| Files and tabs | | Editing | |
|---|---|---|---|
| New / Open path | Ctrl+N / Ctrl+O | Undo / Redo | Ctrl+Z / Ctrl+Y, Ctrl+Shift+Z |
| Open folder | Ctrl+K O | Cut / Copy / Paste (whole line if nothing selected) | Ctrl+X / C / V |
| Save / Save as / All | Ctrl+S / Ctrl+Shift+S / Ctrl+K S | Move line / copy line | Alt+Up,Down / Shift+Alt+Up,Down |
| Close tab / reopen | Ctrl+W / Ctrl+Shift+T | Delete line | Ctrl+Shift+K |
| Next / previous tab | Ctrl+Tab, Ctrl+PageDown / Up | Line below / above | Ctrl+Enter / Ctrl+Shift+Enter |
| Tab 1–9 | Alt+1…9 | Indent / outdent | Tab, Shift+Tab, Ctrl+] / [ |
| Quit | Ctrl+Q | Comment | Ctrl+/ |
| **Find** | | **Cursors and selection** | |
| Find / replace | Ctrl+F / Ctrl+H | Add next occurrence / all | Ctrl+D / Ctrl+Shift+L |
| Next / previous | Enter, F3 / Shift+Enter, Shift+F3 | Add cursor above / below | Ctrl+Alt+Up / Down, Alt+click |
| Replace one / all | Ctrl+Shift+1 / Ctrl+Alt+Enter | Select line | Ctrl+L |
| Select all matches | Alt+Enter | Go to line / bracket | Ctrl+G / Ctrl+Shift+\ |
| Case / word / regex | Alt+C / W / R | **View** | |
| Search in files | Ctrl+Shift+F | Side bar / explorer | Ctrl+B / Ctrl+Shift+E |
| Go to file | Ctrl+P | Wrap / text size | Alt+Z / Ctrl+= − 0 |
| Markdown preview (opens Reader) | Ctrl+Shift+V | Terminal in this folder (external) | Ctrl+` |

In the Glass session Ctrl+W, F1–F4 and Alt+arrows go to the focused application, so these work as listed
(the desktop uses Super, Super+T, Alt+Tab, Super+A, Alt+F4 and Super+Alt+arrows instead).

## Your work is kept safe
- Saving writes a new file beside the old one and swaps it in, keeping permissions; links and hard links stay what
  they were; read-only files are not overwritten.
- Closing with unsaved changes asks. Unsaved text is also copied to `~/.config/glass-desktop/editor-backups/`
  (private to you) every second and comes back the next time the editor starts if it, or the session, died.
- A file changed by another program reloads if you have no unsaved changes; otherwise the tab is marked and saving
  asks before replacing it.
- Binary files are refused. Files that are not UTF-8 open for reading only. Line endings (LF / CRLF) are preserved.
- Deleting from the tree moves to the Trash.

## Not in it (by design or not yet)
Extensions, debugger, git view, integrated terminal, split views, minimap, IntelliSense/language servers, settings
files and custom key bindings, input methods, right-to-left text, and CJK fonts (those characters show as boxes).
Search skips `.git`, `target`, `node_modules`, `build`, `dist` and similar folders, and files over 2 MB; files over
20 MB are not opened; colouring is off above 3 MB. Each launch is its own window.
