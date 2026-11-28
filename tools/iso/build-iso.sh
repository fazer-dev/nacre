#!/usr/bin/env bash
# Build the Nacre live + installer ISO (Arch Linux based, BIOS + UEFI).
#   tools/iso/build-iso.sh [--out DIR] [--src target/release] [--work DIR] [--no-clean] [--name NAME]
#                          [--extra-packages "pkg1 pkg2"] [--serial] [--owner UID:GID]
#   --serial   add a serial console to the boot entries (VMs, servers, automated tests)
#   --owner    give the finished ISO to this user (when the script itself runs as root)
# Needs: archiso (mkarchiso), a release build of Glass (cargo build --release), network access to an Arch mirror,
#        about 6 GB of free disk space, and root for the mkarchiso step (the script calls sudo for it).
# The ISO contains: the live Arch system, the Nacre desktop (compositor, shell, Files, installer), a session that starts
# on tty1 with the graphical installer open, and everything the installer needs to put Nacre on a disk.
# Nothing outside --work and --out is touched.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SRC="$ROOT/target/release"
OUT="$ROOT/build/iso/out"
WORK="$ROOT/build/iso/work"
CLEAN=1
NAME=glass-os
EXTRA=""
SERIAL=0
OWNER=""
die() { echo "build-iso.sh: $*" >&2; exit 1; }
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="${2:?}"; shift 2 ;;
    --src) SRC="${2:?}"; shift 2 ;;
    --work) WORK="${2:?}"; shift 2 ;;
    --no-clean) CLEAN=0; shift ;;
    --name) NAME="${2:?}"; shift 2 ;;
    --extra-packages) EXTRA="${2-}"; shift 2 ;;
    --serial) SERIAL=1; shift ;;
    --owner) OWNER="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
command -v mkarchiso >/dev/null || die "mkarchiso not found - install archiso (sudo pacman -S archiso)"
for b in glass-recovery glass-iso-builder glass-claude glass-print glass-software glass-feedback glass-session glass-shell glass-files glass-photos glass-reader glass-editor glass-calendar glass-markdown glass-installer; do [ -x "$SRC/$b" ] || die "missing $SRC/$b - run: cargo build --release"; done
BASELINE=/usr/share/archiso/configs/baseline
[ -d "$BASELINE" ] || die "archiso baseline profile not found at $BASELINE"

PROFILE="$WORK/profile"
[[ "$NAME" =~ ^[a-z0-9][a-z0-9-]{0,30}$ ]] || die "--name must be lowercase letters, digits and hyphens"
for p in $EXTRA; do [[ "$p" =~ ^[a-z0-9@._+-]+$ ]] || die "invalid package name: $p"; done
AS_ROOT=""; [ "$(id -u)" -eq 0 ] || AS_ROOT=sudo
[ "$CLEAN" -eq 1 ] && { $AS_ROOT rm -rf "$WORK"; }
mkdir -p "$WORK" "$OUT"
rm -rf "$PROFILE"; cp -r "$BASELINE" "$PROFILE"
AIR="$PROFILE/airootfs"

# --- packages and profile identity
cp "$ROOT/tools/iso/packages.x86_64" "$PROFILE/packages.x86_64"
for p in $EXTRA; do echo "$p" >> "$PROFILE/packages.x86_64"; done
cat > "$PROFILE/profiledef.sh" <<'PROF'
#!/usr/bin/env bash
# shellcheck disable=SC2034
iso_name="@ISO_NAME@"
iso_label="GLASS_OS_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
iso_publisher="Nacre Desktop"
iso_application="Nacre live and installer"
iso_version="$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y.%m.%d)"
install_dir="arch"
buildmodes=('iso')
bootmodes=('bios.syslinux'
           'uefi.grub')
arch="x86_64"
pacman_conf="pacman.conf"
airootfs_image_type="squashfs"
airootfs_image_tool_options=('-comp' 'zstd' '-Xcompression-level' '19' '-b' '1M')
file_permissions=(
  ["/etc/shadow"]="0:0:400"
  ["/etc/gshadow"]="0:0:400"
  ["/etc/sudoers.d/10-live"]="0:0:440"
  ["/home/live"]="1000:1000:750"
  ["/home/live/.bash_profile"]="1000:1000:644"
  ["/usr/local/bin/glass-session"]="0:0:755"
  ["/usr/local/bin/glass-shell"]="0:0:755"
  ["/usr/local/bin/glass-files"]="0:0:755"
  ["/usr/local/bin/glass-photos"]="0:0:755"
  ["/usr/local/bin/glass-reader"]="0:0:755"
  ["/usr/local/bin/glass-editor"]="0:0:755"
  ["/usr/local/bin/glass-calendar"]="0:0:755"
  ["/usr/local/bin/glass-claude"]="0:0:755"
  ["/usr/local/bin/glass-print"]="0:0:755"
  ["/usr/local/bin/glass-software"]="0:0:755"
  ["/usr/local/bin/glass-feedback"]="0:0:755"
  ["/usr/local/bin/glass-markdown"]="0:0:755"
  ["/usr/local/bin/glass-recovery"]="0:0:755"
  ["/usr/local/bin/glass-iso-builder"]="0:0:755"
  ["/etc/grub.d/41_nacre_recovery"]="0:0:755"
  ["/etc/initcpio/install/nacre-recovery"]="0:0:755"
  ["/etc/initcpio/hooks/nacre-recovery"]="0:0:755"
  ["/usr/local/bin/glass-installer"]="0:0:755"
  ["/usr/local/bin/glass-start"]="0:0:755"
  ["/usr/local/bin/glass-useradd"]="0:0:755"
)
PROF

sed -i "s|@ISO_NAME@|$NAME|" "$PROFILE/profiledef.sh"

# --- overlay: live user, autologin, session start, motd
cp -r "$ROOT/tools/iso/overlay/." "$AIR/"
echo "glass-live" > "$AIR/etc/hostname"
cat > "$AIR/etc/passwd" <<'EOT'
root:x:0:0:root:/root:/usr/bin/bash
live:x:1000:1000:Live user:/home/live:/bin/bash
EOT
cat > "$AIR/etc/group" <<'EOT'
root:x:0:root
wheel:x:998:live
video:x:985:live
input:x:984:live
audio:x:995:live
live:x:1000:
EOT
cat > "$AIR/etc/shadow" <<'EOT'
root::14871::::::
live::14871::::::
EOT
cat > "$AIR/etc/gshadow" <<'EOT'
root:!*::root
wheel:!*::live
live:!*::
EOT
# services: network and time on the live system
mkdir -p "$AIR/etc/systemd/system/multi-user.target.wants" "$AIR/etc/systemd/system/network-online.target.wants"
ln -sf /usr/lib/systemd/system/NetworkManager.service "$AIR/etc/systemd/system/multi-user.target.wants/NetworkManager.service"
ln -sf /usr/lib/systemd/system/systemd-timesyncd.service "$AIR/etc/systemd/system/sysinit.target.wants/systemd-timesyncd.service" 2>/dev/null || true
rm -f "$AIR/etc/systemd/network/20-ethernet.network"   # NetworkManager manages the network

# --- the Nacre desktop
install -Dm755 "$SRC/glass-session"   "$AIR/usr/local/bin/glass-session"
install -Dm755 "$SRC/glass-shell"     "$AIR/usr/local/bin/glass-shell"
install -Dm755 "$SRC/glass-files"     "$AIR/usr/local/bin/glass-files"
install -Dm755 "$SRC/glass-installer" "$AIR/usr/local/bin/glass-installer"
install -Dm755 "$SRC/glass-photos"    "$AIR/usr/local/bin/glass-photos"
install -Dm755 "$SRC/glass-reader"    "$AIR/usr/local/bin/glass-reader"
install -Dm755 "$SRC/glass-editor"    "$AIR/usr/local/bin/glass-editor"
install -Dm755 "$SRC/glass-calendar"  "$AIR/usr/local/bin/glass-calendar"
install -Dm755 "$SRC/glass-claude" "$AIR/usr/local/bin/glass-claude"
install -Dm755 "$SRC/glass-print" "$AIR/usr/local/bin/glass-print"
install -Dm755 "$SRC/glass-software" "$AIR/usr/local/bin/glass-software"
install -Dm755 "$SRC/glass-feedback" "$AIR/usr/local/bin/glass-feedback"
install -Dm755 "$SRC/glass-markdown"  "$AIR/usr/local/bin/glass-markdown"
install -Dm755 "$ROOT/tools/glass-start" "$AIR/usr/local/bin/glass-start"
install -Dm755 "$SRC/glass-recovery"  "$AIR/usr/local/bin/glass-recovery"
install -Dm755 "$SRC/glass-iso-builder" "$AIR/usr/local/bin/glass-iso-builder"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/wayland-sessions/glass.desktop" | install -Dm644 /dev/stdin "$AIR/usr/share/wayland-sessions/glass.desktop"
for a in glass-iso-builder glass-claude glass-print glass-software glass-feedback glass-files glass-photos glass-viewer glass-reader glass-editor glass-calendar glass-markdown; do
  sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/applications/$a.desktop" | install -Dm644 /dev/stdin "$AIR/usr/share/applications/$a.desktop"
done
# Files is the file manager: it opens folders and answers "Show in folder" from other programs
install -Dm644 "$ROOT/packaging/applications/glass-mimeapps.list" "$AIR/usr/share/applications/glass-mimeapps.list"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/dbus/org.freedesktop.FileManager1.service" | install -Dm644 /dev/stdin "$AIR/usr/local/share/dbus-1/services/org.freedesktop.FileManager1.service"
install -Dm644 "$ROOT/README.md" "$AIR/usr/share/doc/glass-desktop/README.md"
# the Nacre theme for the SDDM login screen (the installed system uses it)
mkdir -p "$AIR/usr/share/sddm/themes" "$AIR/usr/share/glass-desktop"
cp -r "$ROOT/assets/wallpapers" "$AIR/usr/share/glass-desktop/wallpapers"
cp -r "$ROOT/packaging/sddm/glass" "$AIR/usr/share/sddm/themes/glass"
# screen sharing (portal backend registration) and the "Add user" helper
install -Dm644 "$ROOT/packaging/portal/glass.portal" "$AIR/usr/share/xdg-desktop-portal/portals/glass.portal"
install -Dm644 "$ROOT/packaging/portal/glass-portals.conf" "$AIR/usr/share/xdg-desktop-portal/glass-portals.conf"
install -Dm755 "$ROOT/tools/glass-useradd" "$AIR/usr/local/bin/glass-useradd"
# --- starting up: the loading screen, recovery on Esc, and the first start of a flashed computer
install -Dm755 "$ROOT/assets/boot/initcpio/install/nacre-recovery" "$AIR/etc/initcpio/install/nacre-recovery"
install -Dm755 "$ROOT/assets/boot/initcpio/hooks/nacre-recovery" "$AIR/etc/initcpio/hooks/nacre-recovery"
mkdir -p "$AIR/usr/share/plymouth/themes/nacre"
cp "$ROOT/assets/boot/plymouth/"* "$AIR/usr/share/plymouth/themes/nacre/"
install -Dm644 "$ROOT/assets/boot/nacre-setup.service" "$AIR/etc/systemd/system/nacre-setup.service"
install -Dm644 "$ROOT/assets/boot/sddm-after-setup.conf" "$AIR/etc/systemd/system/sddm.service.d/10-nacre-setup.conf"
install -Dm755 "$ROOT/assets/boot/grub-41-nacre-recovery" "$AIR/etc/grub.d/41_nacre_recovery"
# the live system starts the same quiet way, with recovery on Esc
mkdir -p "$AIR/etc/plymouth"
printf '[Daemon]\nTheme=nacre\nShowDelay=0\nDeviceTimeout=8\n' > "$AIR/etc/plymouth/plymouthd.conf"
echo 'HOOKS=(base udev keyboard modconf kms block nacre-recovery plymouth archiso filesystems)' > "$AIR/etc/mkinitcpio.conf.d/archiso.conf"
# what the installer copies into the new system
mkdir -p "$AIR/usr/share/glass-installer"
cat > "$AIR/usr/share/glass-installer/glass-files.txt" <<'LIST'
usr/local/bin/glass-session
usr/local/bin/glass-shell
usr/local/bin/glass-files
usr/local/bin/glass-photos
usr/local/bin/glass-reader
usr/local/bin/glass-editor
usr/local/bin/glass-calendar
usr/local/bin/glass-claude
usr/local/bin/glass-print
usr/local/bin/glass-software
usr/local/bin/glass-feedback
usr/local/bin/glass-markdown
usr/local/bin/glass-start
usr/local/bin/glass-useradd
usr/local/bin/glass-installer
usr/local/bin/glass-recovery
usr/local/bin/glass-iso-builder
etc/initcpio/install/nacre-recovery
etc/initcpio/hooks/nacre-recovery
etc/systemd/system/nacre-setup.service
etc/systemd/system/sddm.service.d/10-nacre-setup.conf
etc/grub.d/41_nacre_recovery
usr/share/plymouth/themes/nacre
usr/share/xdg-desktop-portal/portals/glass.portal
usr/share/xdg-desktop-portal/glass-portals.conf
usr/share/wayland-sessions/glass.desktop
usr/share/applications/glass-files.desktop
usr/share/applications/glass-photos.desktop
usr/share/applications/glass-viewer.desktop
usr/share/applications/glass-reader.desktop
usr/share/applications/glass-editor.desktop
usr/share/applications/glass-calendar.desktop
usr/share/applications/glass-claude.desktop
usr/share/applications/glass-print.desktop
usr/share/applications/glass-software.desktop
usr/share/applications/glass-feedback.desktop
usr/share/applications/glass-markdown.desktop
usr/share/applications/glass-iso-builder.desktop
usr/share/applications/glass-mimeapps.list
usr/local/share/dbus-1/services/org.freedesktop.FileManager1.service
usr/share/doc/glass-desktop/README.md
usr/share/sddm/themes/glass
usr/share/glass-desktop/wallpapers
LIST
cp "$ROOT/crates/glass-installer/packages-target.txt" "$AIR/usr/share/glass-installer/packages-target.txt"

# --- boot menus: Nacre names and a serial console for testing/diagnostics
for f in "$PROFILE"/grub/grub.cfg "$PROFILE"/grub/loopback.cfg "$PROFILE"/syslinux/*.cfg; do
  [ -f "$f" ] || continue
  sed -i -e 's/Arch Linux install medium/Nacre (live + installer)/g' -e 's/Arch Linux/Nacre/g' "$f"
  # straight to the loading screen; Esc at the menu's one-second wait still shows the other entries
  sed -i -e 's/^timeout=15$/timeout=1/' -e 's/^timeout_style=menu$/timeout_style=hidden/' -e 's/^TIMEOUT .*/TIMEOUT 30/' "$f"
  [ "$SERIAL" -eq 1 ] || sed -i -e 's|archisosearchuuid=%ARCHISO_UUID%|archisosearchuuid=%ARCHISO_UUID% quiet splash loglevel=3 rd.udev.log_level=3 vt.global_cursor_default=0|g' "$f"
  [ "$SERIAL" -eq 1 ] && sed -i -e 's|archisosearchuuid=%ARCHISO_UUID%|archisosearchuuid=%ARCHISO_UUID% console=tty0 console=ttyS0,115200|g' "$f"
done

# a second entry with basic graphics, for screens that stay black
. "$ROOT/tools/iso/boot-entries.sh"
add_safe_graphics "$PROFILE"/grub/grub.cfg "$PROFILE"/grub/loopback.cfg "$PROFILE"/syslinux/*.cfg

# --- build (root needed)
echo "building the ISO into $OUT (this downloads packages and takes several minutes)..."
$AS_ROOT mkarchiso -v -w "$WORK/mkarchiso" -o "$OUT" "$PROFILE"
$AS_ROOT chown -R "${OWNER:-$(id -u):$(id -g)}" "$OUT" "$WORK" 2>/dev/null || true
ls -lh "$OUT"/*.iso
