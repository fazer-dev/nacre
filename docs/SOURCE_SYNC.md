# Sharing the source (GitHub)

`nacre-source` keeps Nacre's source on several computers in step through one **private** Git repository, so that a
change made on real hardware is saved and reaches the others.

| Command | What it does |
|---|---|
| `nacre-source connect URL` | Looks through the whole history for keys, shares through URL, and from then on sends every commit by itself. |
| `nacre-source setup [URL]` | On a computer installed from an image: installs the build tools, fetches the source, builds, installs, and offers to make the login screen start that copy. |
| `nacre-source update` | Gets changes (this computer's own commits stay on top), builds, saves the present programs, installs. |
| `nacre-source send [MESSAGE]` | Commits the changes made here, **only if they build**, takes in others' changes and sends. |
| `nacre-source status` / `push` / `auto on\|off` | How it stands; send unsent commits; automatic sending. |

Claude Studio → Improve Nacre → **Shared repository** has *Get updates and install* and *Send my changes*.

## First time, on the computer that has the source
1. On github.com create a **private**, **empty** repository (no README, no licence).
2. Sign in: `sudo pacman -S --needed github-cli` then `gh auth login` (choose HTTPS).
3. `bash tools/nacre-source connect https://github.com/YOU/nacre.git`

## A computer already running Nacre from an image
```
sudo pacman -Syu --needed git github-cli
gh auth login
gh repo clone YOU/nacre ~/Projects/glass-desktop
~/Projects/glass-desktop/tools/nacre-source setup
```
Images built after the source was connected carry `nacre-source` and the repository's address; there
`nacre-source setup` is enough after signing in.

## How it protects the shared copy
- A commit that adds something shaped like a key or token (GitHub, Anthropic, AWS, Tailscale, Slack, private keys) is
  refused. This catches known shapes only: it is not a guarantee, so keep secrets out of the folder.
- Automatic sending pushes **commits** only, never uncommitted files. If the repository moved on, nothing is forced: a
  notification says to run *update*. Clashing edits stop the update and change nothing.
- `send` commits the project's folders and top-level documents, and changes to tracked files; new files elsewhere are
  listed and left out.
- An update needs no uncommitted changes, and installs nothing unless the build succeeds. To go back:
  `glass-claude --restore`.

"Installed code" here means the source a computer's copy was built from: programs cannot be turned back into code, so
change the source on that computer, then *send*.

## Limits
Updates build on the computer itself (needs a few GB free and some minutes). Nothing updates without being asked.
Anyone who can write to the repository can change what the other computers install: keep it private and your GitHub
account protected.

Tests: `bash tools/test_nacre_source.sh` (a local repository stands in for GitHub; building and installing are
stand-ins).
