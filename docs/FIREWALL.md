# Firewall

**Firewall** (`glass-firewall`) is Nacre's front end to `ufw`. New installs have the firewall on (incoming blocked,
outgoing allowed), AppArmor and kernel hardening, unless switched off in the installer.

* The switch, the default for incoming and outgoing connections, the numbered rules, new rules (allow, block, refuse or
  limit; a port or range; TCP, UDP or both; from anywhere, an address or a network) and common services.
* **Protection** shows whether the firewall, AppArmor, kernel hardening and disk encryption are in place, and
  "Check now" compares installed packages with the Arch security tracker (`arch-audit`, needs internet).

## Administrator access
Reading the on/off state and defaults needs no password. Listing or changing rules does. When the program is installed
where only the administrator can change it (as on a Nacre computer, `/usr/local/bin`), one helper started with `pkexec`
asks once per window and accepts only the requests above, checked again on its side. A copy in your own folders runs
`ufw` through `pkexec` for each request instead, so a program you could replace is never run as the administrator.

Deleting a rule first checks that the rule at that number still reads as shown.
