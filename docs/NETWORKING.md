# Networking (Settings → Wi-Fi & Network)

The first page lists Wi-Fi networks, and below them:

* **Airplane mode** (every radio off), a **hotspot** (NetworkManager makes the password and the page shows it;
  starting it takes Wi-Fi away from its current network) and a **connection check** (router, name lookup, internet).
* **Connection Details:** address, router, DNS, IPv6 and hardware address of each connection. **Change…** sets
  automatic or manual IPv4, **DNS** (automatic, Cloudflare, Quad9, Google or your own, for IPv4 and IPv6),
  connecting automatically, metered, and a private (random) Wi-Fi hardware address. A connection in use is restarted.
* **Saved Networks:** connect, disconnect, change or forget (asks twice), and join a **hidden** network.
* **VPN:** connect or remove saved VPNs, **import a WireGuard** `.conf`, and see Tailscale (managed in Remote
  Desktop).

Everything goes through NetworkManager (`nmcli`), which asks for the administrator password where it must. A Wi-Fi
password is passed on standard input, never on a command line. These pages act only in a real Nacre session.

Tests: `cargo test -p glass-shell --lib net_ui` with a stand-in `nmcli`. **Not tested** against the real
NetworkManager of a computer (that would change its network).
