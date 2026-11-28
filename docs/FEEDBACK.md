# Feedback (`glass-feedback`)

A list of things to fix. Write an item and press **Add** (or Ctrl+Enter); open it from the launcher or by right-clicking
the desktop → *Write feedback…*. Items can be edited, marked done, reopened and deleted (deleting asks first).

**Asking for the fixes:** tell Claude Code, in this project, `Feedback MOTHERFUCKER`. It reads the open items, fixes
them one by one, and marks each done with a note that appears under the item.

**Files and command line:** `~/.config/glass-desktop/feedback.json`, changed only under a lock, so the app and the
command line do not undo each other.
```
glass-feedback --list [--all]
glass-feedback --add TEXT
glass-feedback --done ID [NOTE]
glass-feedback --reopen ID [NOTE]
```
A damaged file is renamed aside, never overwritten.
