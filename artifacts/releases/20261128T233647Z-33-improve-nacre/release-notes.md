# Round 33 — Claude Studio: Improve Nacre

## What was added
A panel in Claude Studio, and "Fix with Claude" in the Feedback app, that run Claude Code on Nacre's own source: a
described change, the Feedback list, or "find something to improve". The installed build is saved first and can be
restored from the window, with `sh …/restore.sh`, or `glass-claude --restore`. See docs/CLAUDE_STUDIO.md.

## Screenshot
`improve-nacre.png`: the panel in its test, with a stand-in `claude` (not the real one).

## Verification
- Claude Studio and Feedback tests pass (3 and 1), with a stand-in `claude`: what it is started with, the saved build,
  restoring all three ways, the commit and new-build notices, and the layout.
- The installed `claude` 2.1.332 accepts the options used (checked with `--help` only; no session was started).
- Install and image script tests pass.

## Not tested
- A real Claude Code session: whether it finishes a change on its own, which questions it still asks, plan limits.
