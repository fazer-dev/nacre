# Claude Studio

A window around the **Claude Code** command line tool (`glass-claude [FOLDER] [--resume ID]`), written for Glass
after the behaviour of the Claude panel in lukpednoi/Anserin. It is an original implementation: no code or artwork
from that project (which is AGPL-3.0) or from Anthropic is included. It is not made by Anthropic.

- **Terminal** in the middle runs your own `claude`. Ctrl+Shift+C / Ctrl+Shift+V, Shift+Enter for a new line,
  Shift+PageUp to scroll back, drop files to type their paths. Click in what you are typing to move the cursor there:
  the terminal passes the mouse to programs that ask for it. Then dragging selects inside Claude Code (which copies
  it); **Shift**+drag selects with the window instead.
- **Left:** files it edited (open the changes in a tab), memory files, commands (pin the ones you use; they are typed
  into the session), recent sessions (resume), working folder and account.
- **Right:** model and effort, context used, plan limits, its task list.

## Improve Nacre

The spark in the left rail (or **Fix with Claude** in the Feedback app, or `glass-claude --improve …`) has Claude Code
change the desktop itself:

1. Write what should change and press **Make this change** (Enter), or **Fix my Feedback list**, or **Find something to
   improve**.
2. The installed programs are saved first. Then your `claude` opens in the terminal, in Nacre's source folder, told to
   follow the project's rules: work in small steps, test, never use sudo or change the host, commit locally, never
   publish, and install only a build that passed. It uses Sonnet unless you pick another model.
3. The panel lists the changes it commits and says when a new build is installed: close and reopen Nacre to use it.

**Shared repository:** when the source is connected to one (SOURCE_SYNC.md), the panel says what has not been sent and
offers *Get updates and install* and *Send my changes*; Claude's commits are sent as they are made.

**How freely** it works:

| Choice | Meaning |
|---|---|
| On its own (default) | File edits in the source and the listed commands (`cargo build/test/check/clippy`, `git status/diff/log/show/add/commit`, `tools/install.sh`, `tools/test_install.sh`, the Feedback command, `ls`, `rg`, `grep`) go ahead without asking; anything else still asks in the terminal. Building and testing run the code in the folder, including what Claude just wrote. |
| Ask me | Claude Code's usual questions. |
| Plan first | It proposes a plan and waits for your yes. |

Permission checks are never switched off.

**Going back:** the last three saved builds are listed; clicking one puts it back. If Nacre will not start, from another
desktop or a console run `sh ~/.local/share/glass-desktop/snapshots/<time>/restore.sh` (or `glass-claude --restore`).
Restoring changes the installed programs only; the source and its history stay.

It needs Claude Code installed and signed in, and the source folder on this computer (found from where the copy was
installed; installed images do not carry the source).

**How it knows:** the session is started with `--settings` pointing at a temporary file that adds hooks and a status
line reporting to the window (in a private folder removed on exit). Your own settings files are not changed; inside
this window your own status line is replaced.

It reads `~/.claude/projects` to list sessions and `~/.claude` / the project for command and memory files, and sends
nothing anywhere itself.

**Limits:** the window is tested against a stand-in script, not with your account; if a model name or report field
differs from the real tool, tell Glass Feedback. Clicking to move the cursor was checked once against Claude Code
2.1.332 run with no network, an empty home and a made-up key. Needs Claude Code installed and signed in.
