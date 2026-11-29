# Round 35 — fonts, SSH, Remote Desktop, firewall and networking

## What was added
- **Fonts** (docs/FONTS.md): the whole Google Fonts catalogue as system or widget font; widget font, text size and
  bold, for all widgets or each one.
- **SSH** (docs/SSH.md): saved and configured computers, terminal tabs, files, tunnels, keys, this computer's server.
- **Remote Desktop** (docs/REMOTE_DESKTOP.md): Moonlight to control, Sunshine to share, Tailscale across networks.
- **Firewall** (docs/FIREWALL.md): services opened to the local network, Tailscale or anywhere; open ports; blocked
  connections.
- **Network settings** (docs/NETWORKING.md): connection details and DNS, saved and hidden networks, WireGuard, hotspot,
  airplane mode, connection check.
- The installer images list OpenSSH, Moonlight and Tailscale.

## Screenshots (from tests with stand-in programs)
`google-fonts.jpg`, `widget-lettering.jpg`, `ssh.jpg`, `remote-desktop.jpg`, `firewall.jpg`, `network.jpg`.

## Verification (code at commit e5f4ddc)
- Full run: 431 passed, 11 ignored, 1 failed only because sound was switched off for the run (`glass-ui`
  tests/sound.rs). Its doc-test errors came from another session adding a file to the tree during the run.
- Google font downloads checked for real into temporary folders.
- Install and image script tests passed. The images were not rebuilt.

## Not tested
A real SSH server or remote computer, a real Sunshine/Moonlight session or Tailscale account, two separate networks,
the real firewall and the real NetworkManager of a computer.
