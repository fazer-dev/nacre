# SSH

**SSH** (`glass-ssh`, `glass-ssh NAME` connects at once, `--list` prints them) manages the computers you sign in to. It
runs the OpenSSH programs; it stores no passwords or passphrases and never changes `~/.ssh/config`.

## Computers
- **Saved**: name, address, user, port, key file, jump hosts and port forwards, in
  `~/.config/glass-desktop/ssh-hosts.json` (readable by you only).
- **From your SSH configuration**: the named hosts of `~/.ssh/config` and the files it includes; connected to by their
  alias, so ssh applies your settings. *Make a saved copy* to change one here.
- **On your Tailscale network**: the other computers Tailscale knows, when it is signed in.

| Button | What happens |
|---|---|
| Connect | A tab with a terminal running `ssh` (with the forwards). Passwords are typed there. |
| Files | `sftp` in a tab (`ls`, `cd`, `get`, `put`). |
| Tunnel only | Only the forwards (`ssh -N`), staying open in a tab. |
| Copy my key | `ssh-copy-id`, so that you can sign in without a password. |
| Test | Tries to sign in without asking anything, and says in words what stands in the way. |
| Forget identity | `ssh-keygen -R` for a computer that was reinstalled (asks twice). |

Terminal keys: Ctrl+Shift+C / Ctrl+Shift+V, right-click copies or pastes, wheel scrolls.

## Keys
Lists `~/.ssh/*.pub` with fingerprints; copy a public key, add one to the agent, use one for a computer, or make a new
ED25519 key (`ssh-keygen` asks for the passphrase in a terminal; an existing key is never replaced).

## This computer
Whether the SSH server (`sshd`) runs, turning it on or off (administrator password), the commands others can use to
reach you, and how many keys are allowed in.

## From another network
SSH alone needs the other computer to be reachable. With both computers signed in to the same **Tailscale** network
(see REMOTE_DESKTOP.md), use its Tailscale name: no router settings needed.

Tests: `cargo test -p glass-ssh` runs against a temporary home folder with stand-ins for every program. Not tested
against a real remote computer or a real server.

Programs on the other computer that ask for the mouse (editors, monitors) receive clicks and the wheel; Shift keeps
them for selecting text here.
