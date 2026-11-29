# Firewall

**Firewall** (`glass-firewall`) is Nacre's front end to `ufw`. New installs have the firewall on (incoming blocked,
outgoing allowed), AppArmor and kernel hardening, unless switched off in the installer.

* The switch, the default for incoming and outgoing connections, the numbered rules, and new rules (allow, block,
  refuse or limit; a port or range; TCP, UDP or both; from anywhere, an address or a network; with no port, everything
  from that address).
* **Common services** (SSH, Remote Desktop, web, Windows sharing, Syncthing, KDE Connect, printing, discovery,
  Minecraft), opened to your **local network** (the private networks you are on when you press it), to **Tailscale
  only**, or to **anywhere**. `glass-firewall --allow NAME` (or `NAME-tailscale`) opens the window asking whether to
  let that service in; Remote Desktop uses this. A "local network" rule names today's network: on another network,
  add it again.
* **Open ports**: what programs on this computer are listening on (`ss`), whether only this computer can reach them,
  and **Open** (to the chosen scope) or **Close** (a block placed before the other rules).
* **Turned away**: connections the firewall blocked, from the kernel log (needs the `systemd-journal` or `wheel`
  group), gathered by address and port, with **Block address** (everything from it, placed first) and **Let in** (that
  address to that port). The logging level is set here.
* **Protection** shows whether the firewall, AppArmor, kernel hardening and disk encryption are in place, and
  "Check now" compares installed packages with the Arch security tracker (`arch-audit`, needs internet).

## Administrator access
Reading the on/off state and defaults needs no password. Listing or changing rules does. When the program is installed
where only the administrator can change it (as on a Nacre computer, `/usr/local/bin`), one helper started with `pkexec`
asks once per window and accepts only the requests above, checked again on its side. A copy in your own folders runs
`ufw` through `pkexec` for each request instead, so a program you could replace is never run as the administrator.

Deleting a rule first checks that the rule at that number still reads as shown.
