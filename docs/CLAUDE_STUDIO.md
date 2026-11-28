# Claude Studio

A window around the **Claude Code** command line tool (`glass-claude [FOLDER] [--resume ID]`), written for Glass
after the behaviour of the Claude panel in lukpednoi/Anserin. It is an original implementation: no code or artwork
from that project (which is AGPL-3.0) or from Anthropic is included. It is not made by Anthropic.

- **Terminal** in the middle runs your own `claude`. Ctrl+Shift+C / Ctrl+Shift+V, Shift+Enter for a new line,
  Shift+PageUp to scroll back, drop files to type their paths.
- **Left:** files it edited (open the changes in a tab), memory files, commands (pin the ones you use; they are typed
  into the session), recent sessions (resume), working folder and account.
- **Right:** model and effort, context used, plan limits, its task list.

**How it knows:** the session is started with `--settings` pointing at a temporary file that adds hooks and a status
line reporting to the window (in a private folder removed on exit). Your own settings files are not changed; inside
this window your own status line is replaced.

It reads `~/.claude/projects` to list sessions and `~/.claude` / the project for command and memory files, and sends
nothing anywhere itself.

**Limits:** tested only against a stand-in script, **not yet run with the real `claude`** (so as not to use your
account); if a model name or report field differs from the real tool, tell Glass Feedback. Needs Claude Code
installed and signed in.
