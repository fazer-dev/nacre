# Remote Desktop

**Remote Desktop** (`glass-remote`, `glass-remote NAME` connects to a saved computer, `--share` opens sharing) uses
**Sunshine** to share a computer and **Moonlight** to see and control it: low-delay video with sound, keyboard, mouse
and controllers. **Tailscale** lets the two find each other on different networks.

## Setting up two computers
1. **Both:** *Reach from anywhere* → install and sign in to Tailscale with the same account. (Free for personal use; it
   is a service of Tailscale Inc., and signing in is done on its own web page.)
2. **The computer to be controlled:** *Share this computer* → **Start sharing**, and *Start when I sign in*. The first
   time, type a user name and password and press **Set as the first one**. **Allow in Firewall** opens the ports.
3. **The computer you sit at:** *Control another computer* → pick it under *On your Tailscale network* → **Pair**. Four
   digits appear.
4. **Back on the shared computer:** type them under *A computer asking to pair*, give it a name, **Accept**.
5. **Connect.** Ctrl+Alt+Shift+Q leaves the session.

Per computer: picture size (720p–4K), 30–120 frames a second, bitrate, which Sunshine application to open (*List its
apps*), full screen, desktop-style pointer, and sound on the other computer too. Saved in
`~/.config/glass-desktop/remote.json`.

## Across networks
| Way | What it needs |
|---|---|
| Same home or office network | Nothing: type the computer's name or address. |
| **Tailscale** (recommended) | Both signed in to the same account. Encrypted (WireGuard); no router settings. |
| Router port forwarding | Forward TCP 47984, 47989, 48010 and UDP 47998–48000, or switch on UPnP in the app. Anyone on the internet can then reach Sunshine: use a strong password. |

Another VPN (WireGuard, ZeroTier) also works: type the address it gives.

## What it changes on the computer
Starting, stopping and enabling Sunshine's user service; installing Moonlight or Tailscale when you press the button
(administrator password); `tailscale up --operator=<you>` at sign-in, which lets you switch Tailscale on and off
afterwards without the password; the `upnp` line of `~/.config/sunshine/sunshine.conf` (the earlier file is kept as
`sunshine.conf.before-nacre`). Sunshine's password is typed when needed, passed to `curl` on its standard input, and
never saved.

## Installing the pieces
Moonlight (`moonlight-qt`) and Tailscale are in the Arch repositories and on new Nacre installations. Sunshine is not
in those repositories: it is on Flathub (`dev.lizardbyte.app.Sunshine`, from Software), whose version needs a one-time
setup for input devices that its page describes.

## Tested
`cargo test -p glass-remote`: every program is a stand-in; Sunshine's web interface is a local stand-in asked with the
real `curl`. **Not tested** against a real Sunshine, Moonlight session or Tailscale account, and not across two real
networks.
