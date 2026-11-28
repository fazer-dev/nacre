# External drives

When a USB stick, memory card or external disk is connected, the Nacre session asks: **Open** (mount and show it in
Files), **Mount only**, or **Ignore**, with "Always do this for this drive". Enter opens, Escape ignores. Nothing is
mounted before an answer.

**Settings → Drives** lists what is connected (mount, unmount, eject), sets the standing choice (ask, mount and open,
mount quietly, nothing), turns drive notifications on or off, and forgets remembered drives. Notifications say when a
drive is ready or safe to remove, why mounting or ejecting failed, and warn when a mounted drive is pulled out.

Drives already connected when the session starts are only mounted if that is the standing or remembered choice; they
are never opened or asked about. Internal disks are not touched (Files still lists them).

Mounting uses `udisksctl`, so the system's rules apply. Only the real Nacre session watches drives; in a window inside
another desktop that desktop does it (`GLASS_DRIVES=1` turns it on there too). The installer and first-start setup
never mount anything.
