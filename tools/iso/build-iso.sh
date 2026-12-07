#!/usr/bin/env bash
# Build the Nacre live + installer ISO (Arch Linux based, BIOS + UEFI).
#   tools/iso/build-iso.sh [--out DIR] [--src target/release] [--work DIR] [--no-clean] [--name NAME]
#                          [--extra-packages "pkg1 pkg2"] [--serial] [--owner UID:GID]
#                          [--type live|flash] [--offline] [--recipe DIR] [--pkg-dir DIR] [--aur "pkg1 pkg2"]
#   --type     live (default): try Nacre, then install. flash: write Nacre to disks; it is set up at its first start
#   --offline  carry every package on the medium, so installing needs no internet
#   --recipe   defaults for installs: preset.json, packages-target.txt, skel/ (new users' files), root/ (system files)
#   --pkg-dir  folder of package files (*.pkg.tar.zst) to install into new systems
#   --aur      AUR packages to build (needs base-devel, and the build dependencies already installed)
#   --serial   add a serial console to the boot entries (VMs, servers, automated tests)
#   --owner    give the finished ISO to this user (when the script itself runs as root)
# Needs: archiso (mkarchiso), a release build of Nacre (cargo build --release), network access to an Arch mirror and
#        about 7 GB of free disk space (more with --offline). With archiso 87 or newer and an entry in /etc/subuid it
#        builds without root; otherwise the script uses sudo for the steps that need it.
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
TYPE=live
OFFLINE=0
RECIPE=""
PKGDIR=""
AUR=""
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
    --type) TYPE="${2:?}"; shift 2 ;;
    --offline) OFFLINE=1; shift ;;
    --recipe) RECIPE="${2:?}"; shift 2 ;;
    --pkg-dir) PKGDIR="${2:?}"; shift 2 ;;
    --aur) AUR="${2-}"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d'; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
command -v mkarchiso >/dev/null || die "mkarchiso not found - install archiso (sudo pacman -S archiso)"
for b in glass-clocks glass-calc glass-keyring glass-welcome glass-remote glass-ssh glass-sync glass-sound-studio glass-firewall glass-recovery glass-iso-builder glass-claude glass-print glass-software glass-feedback glass-session glass-shell glass-files glass-photos glass-reader glass-editor glass-calendar glass-markdown glass-installer; do [ -x "$SRC/$b" ] || die "missing $SRC/$b - run: cargo build --release"; done
BASELINE=/usr/share/archiso/configs/baseline
[ -d "$BASELINE" ] || die "archiso baseline profile not found at $BASELINE"

case "$TYPE" in live|flash) ;; *) die "--type is live or flash" ;; esac
[ -z "$RECIPE" ] || [ -d "$RECIPE" ] || die "recipe folder not found: $RECIPE"
[ -z "$PKGDIR" ] || [ -d "$PKGDIR" ] || die "package folder not found: $PKGDIR"
for p in $AUR; do [[ "$p" =~ ^[a-z0-9][a-z0-9@._+-]*$ ]] || die "invalid package name: $p"; done
PROFILE="$WORK/profile"
[[ "$NAME" =~ ^[a-z0-9][a-z0-9-]{0,30}$ ]] || die "--name must be lowercase letters, digits and hyphens"
for p in $EXTRA; do [[ "$p" =~ ^[a-z0-9@._+-]+$ ]] || die "invalid package name: $p"; done
# how to do the parts that need to look like root: nothing when we are, a user namespace when archiso can build that way,
# sudo otherwise
AS_ROOT=""; ROOTLESS=0
if [ "$(id -u)" -ne 0 ]; then
  if [ "${NACRE_SUDO:-0}" != 1 ] && grep -q -- '--map-auto' "$(command -v mkarchiso)" && grep -q "^$(id -un):" /etc/subuid 2>/dev/null && unshare --map-auto --map-root-user true 2>/dev/null; then
    ROOTLESS=1; AS_ROOT="unshare --map-auto --map-root-user"
  else
    AS_ROOT=sudo
  fi
fi
# a clean build keeps the downloaded packages: they are checked against the repositories anyway
if [ "$CLEAN" -eq 1 ] && [ -d "$WORK" ]; then $AS_ROOT find "$WORK" -mindepth 1 -maxdepth 1 ! -name pkgcache -exec rm -rf {} +; fi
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
iso_label="NACRE_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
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
  # readable by all: building without root, mkarchiso must be able to look inside
  ["/home/live"]="1000:1000:755"
  ["/home/live/.bash_profile"]="1000:1000:644"
  ["/usr/local/bin/glass-session"]="0:0:755"
  ["/usr/local/bin/glass-shell"]="0:0:755"
  ["/usr/local/bin/glass-files"]="0:0:755"
  ["/usr/local/bin/glass-photos"]="0:0:755"
  ["/usr/local/bin/glass-reader"]="0:0:755"
  ["/usr/local/bin/glass-editor"]="0:0:755"
  ["/usr/local/bin/glass-calendar"]="0:0:755"
  ["/usr/local/bin/glass-clocks"]="0:0:755"
  ["/usr/local/bin/glass-calc"]="0:0:755"
  ["/usr/local/bin/glass-keyring"]="0:0:755"
  ["/usr/local/bin/glass-welcome"]="0:0:755"
  ["/usr/local/bin/glass-remote"]="0:0:755"
  ["/usr/local/bin/glass-ssh"]="0:0:755"
  ["/usr/local/bin/glass-sync"]="0:0:755"
  ["/usr/local/bin/glass-sound-studio"]="0:0:755"
  ["/usr/local/bin/glass-firewall"]="0:0:755"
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
  ["/usr/local/bin/nacre-source"]="0:0:755"
  ["/usr/local/bin/nacre-welcome-system"]="0:0:755"
  ["/usr/local/bin/nacre-login-wallpaper"]="0:0:755"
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
ln -sf /etc/systemd/system/nacre-pacman-init.service "$AIR/etc/systemd/system/multi-user.target.wants/nacre-pacman-init.service"

# --- the Nacre desktop
install -Dm755 "$SRC/glass-session"   "$AIR/usr/local/bin/glass-session"
install -Dm755 "$SRC/glass-shell"     "$AIR/usr/local/bin/glass-shell"
install -Dm755 "$SRC/glass-files"     "$AIR/usr/local/bin/glass-files"
install -Dm755 "$SRC/glass-installer" "$AIR/usr/local/bin/glass-installer"
install -Dm755 "$SRC/glass-photos"    "$AIR/usr/local/bin/glass-photos"
install -Dm755 "$SRC/glass-reader"    "$AIR/usr/local/bin/glass-reader"
install -Dm755 "$SRC/glass-editor"    "$AIR/usr/local/bin/glass-editor"
install -Dm755 "$SRC/glass-calendar"  "$AIR/usr/local/bin/glass-calendar"
install -Dm755 "$SRC/glass-clocks" "$AIR/usr/local/bin/glass-clocks"
install -Dm755 "$SRC/glass-calc" "$AIR/usr/local/bin/glass-calc"
install -Dm755 "$SRC/glass-keyring" "$AIR/usr/local/bin/glass-keyring"
install -Dm755 "$SRC/glass-welcome" "$AIR/usr/local/bin/glass-welcome"
install -Dm755 "$SRC/glass-remote" "$AIR/usr/local/bin/glass-remote"
install -Dm755 "$SRC/glass-ssh" "$AIR/usr/local/bin/glass-ssh"
install -Dm755 "$SRC/glass-sync" "$AIR/usr/local/bin/glass-sync"
install -Dm755 "$SRC/glass-sound-studio" "$AIR/usr/local/bin/glass-sound-studio"
install -Dm755 "$SRC/glass-firewall" "$AIR/usr/local/bin/glass-firewall"
install -Dm755 "$SRC/glass-claude" "$AIR/usr/local/bin/glass-claude"
install -Dm755 "$SRC/glass-print" "$AIR/usr/local/bin/glass-print"
install -Dm755 "$SRC/glass-software" "$AIR/usr/local/bin/glass-software"
install -Dm755 "$SRC/glass-feedback" "$AIR/usr/local/bin/glass-feedback"
install -Dm755 "$SRC/glass-markdown"  "$AIR/usr/local/bin/glass-markdown"
install -Dm755 "$ROOT/tools/glass-start" "$AIR/usr/local/bin/glass-start"
install -Dm755 "$SRC/glass-recovery"  "$AIR/usr/local/bin/glass-recovery"
install -Dm755 "$SRC/glass-iso-builder" "$AIR/usr/local/bin/glass-iso-builder"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/wayland-sessions/glass.desktop" | install -Dm644 /dev/stdin "$AIR/usr/share/wayland-sessions/glass.desktop"
for a in glass-clocks glass-calc glass-keyring glass-welcome glass-remote glass-ssh glass-sync glass-sound-studio glass-firewall glass-iso-builder glass-claude glass-print glass-software glass-feedback glass-files glass-photos glass-viewer glass-reader glass-editor glass-calendar glass-markdown; do
  sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/applications/$a.desktop" | install -Dm644 /dev/stdin "$AIR/usr/share/applications/$a.desktop"
done
# Files is the file manager: it opens folders and answers "Show in folder" from other programs
install -Dm644 "$ROOT/packaging/applications/glass-mimeapps.list" "$AIR/usr/share/applications/glass-mimeapps.list"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/dbus/org.freedesktop.FileManager1.service" | install -Dm644 /dev/stdin "$AIR/usr/local/share/dbus-1/services/org.freedesktop.FileManager1.service"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/dbus/org.freedesktop.secrets.service" | install -Dm644 /dev/stdin "$AIR/usr/local/share/dbus-1/services/org.freedesktop.secrets.service"
install -Dm644 "$ROOT/README.md" "$AIR/usr/share/doc/glass-desktop/README.md"
# the Nacre theme for the SDDM login screen (the installed system uses it)
mkdir -p "$AIR/usr/share/sddm/themes" "$AIR/usr/share/glass-desktop"
cp -rL "$ROOT/assets/wallpapers" "$AIR/usr/share/glass-desktop/wallpapers"
cp -r "$ROOT/packaging/sddm/glass" "$AIR/usr/share/sddm/themes/glass"
# screen sharing (portal backend registration) and the "Add user" helper
install -Dm644 "$ROOT/packaging/portal/glass.portal" "$AIR/usr/share/xdg-desktop-portal/portals/glass.portal"
install -Dm644 "$ROOT/packaging/portal/glass-files.portal" "$AIR/usr/share/xdg-desktop-portal/portals/glass-files.portal"
install -Dm644 "$ROOT/packaging/portal/glass-portals.conf" "$AIR/usr/share/xdg-desktop-portal/glass-portals.conf"
sed "s|@BINDIR@|/usr/local/bin|g" "$ROOT/packaging/dbus/org.freedesktop.impl.portal.desktop.glassfiles.service" | install -Dm644 /dev/stdin "$AIR/usr/local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.glassfiles.service"
install -Dm755 "$ROOT/tools/glass-useradd" "$AIR/usr/local/bin/glass-useradd"
install -Dm755 "$ROOT/tools/nacre-source" "$AIR/usr/local/bin/nacre-source"
install -Dm755 "$ROOT/tools/nacre-welcome-system" "$AIR/usr/local/bin/nacre-welcome-system"
install -Dm755 "$ROOT/tools/nacre-login-wallpaper" "$AIR/usr/local/bin/nacre-login-wallpaper"
# where installed systems get changes from: this source's shared repository, never with a password in it
origin="$(git -C "$ROOT" remote get-url origin 2>/dev/null || true)"
case "$origin" in
  https://*@*|"") ;;
  *) mkdir -p "$AIR/usr/share/nacre" && printf '%s\n' "$origin" > "$AIR/usr/share/nacre/source-url" ;;
esac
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
usr/local/bin/glass-clocks
usr/local/bin/glass-calc
usr/local/bin/glass-keyring
usr/local/bin/glass-welcome
usr/local/bin/glass-remote
usr/local/bin/glass-ssh
usr/local/bin/glass-sync
usr/local/bin/glass-sound-studio
usr/local/bin/glass-firewall
usr/local/bin/glass-claude
usr/local/bin/glass-print
usr/local/bin/glass-software
usr/local/bin/glass-feedback
usr/local/bin/glass-markdown
usr/local/bin/glass-start
usr/local/bin/glass-useradd
usr/local/bin/nacre-source
usr/local/bin/nacre-welcome-system
usr/local/bin/nacre-login-wallpaper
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
usr/share/xdg-desktop-portal/portals/glass-files.portal
usr/local/share/dbus-1/services/org.freedesktop.impl.portal.desktop.glassfiles.service
usr/share/xdg-desktop-portal/glass-portals.conf
usr/share/wayland-sessions/glass.desktop
usr/share/applications/glass-files.desktop
usr/share/applications/glass-photos.desktop
usr/share/applications/glass-viewer.desktop
usr/share/applications/glass-reader.desktop
usr/share/applications/glass-editor.desktop
usr/share/applications/glass-calendar.desktop
usr/share/applications/glass-clocks.desktop
usr/share/applications/glass-calc.desktop
usr/share/applications/glass-keyring.desktop
usr/share/applications/glass-welcome.desktop
usr/share/applications/glass-remote.desktop
usr/share/applications/glass-ssh.desktop
usr/share/applications/glass-sync.desktop
usr/share/applications/glass-sound-studio.desktop
usr/share/applications/glass-firewall.desktop
usr/share/applications/glass-claude.desktop
usr/share/applications/glass-print.desktop
usr/share/applications/glass-software.desktop
usr/share/applications/glass-feedback.desktop
usr/share/applications/glass-markdown.desktop
usr/share/applications/glass-iso-builder.desktop
usr/share/applications/glass-mimeapps.list
usr/local/share/dbus-1/services/org.freedesktop.FileManager1.service
usr/local/share/dbus-1/services/org.freedesktop.secrets.service
usr/share/doc/glass-desktop/README.md
usr/share/sddm/themes/glass
usr/share/glass-desktop/wallpapers
LIST
cp "$ROOT/crates/glass-installer/packages-target.txt" "$AIR/usr/share/glass-installer/packages-target.txt"
# the ISO Creator and what it builds from, so an installed Nacre can make media too
KIT="$AIR/usr/share/glass-desktop/kit"
mkdir -p "$KIT/tools" "$KIT/crates/glass-installer"
cp -r "$ROOT/tools/iso" "$ROOT/tools/glass-start" "$ROOT/tools/glass-useradd" "$ROOT/tools/nacre-source" "$ROOT/tools/nacre-welcome-system" "$ROOT/tools/nacre-login-wallpaper" "$KIT/tools/"
cp -r "$ROOT/packaging" "$ROOT/assets" "$KIT/"
rm -rf "$KIT/assets/wallpapers"; ln -s ../../wallpapers "$KIT/assets/wallpapers"
cp "$ROOT/README.md" "$KIT/"
cp "$ROOT/crates/glass-installer/packages-target.txt" "$KIT/crates/glass-installer/"
echo "usr/share/glass-desktop/kit" >> "$AIR/usr/share/glass-installer/glass-files.txt"
echo "usr/share/glass-installer" >> "$AIR/usr/share/glass-installer/glass-files.txt"

# --- the image maker's choices for new systems
NACRE="$AIR/usr/share/nacre"
mkdir -p "$NACRE"
TARGET="$AIR/usr/share/glass-installer/packages-target.txt"
if [ -n "$RECIPE" ]; then
  [ -f "$RECIPE/packages-target.txt" ] && cp "$RECIPE/packages-target.txt" "$TARGET"
  [ -f "$RECIPE/preset.json" ] && cp "$RECIPE/preset.json" "$NACRE/preset.json"
  for d in skel root; do
    if [ -d "$RECIPE/$d" ]; then mkdir -p "$NACRE/preset" && cp -a "$RECIPE/$d" "$NACRE/preset/"; fi
  done
fi

# --- package files and AUR packages become a small repository on the medium
LOCAL="$WORK/local-packages"
rm -rf "$LOCAL"; mkdir -p "$LOCAL"
if [ -n "$PKGDIR" ]; then
  find "$PKGDIR" -maxdepth 1 -name '*.pkg.tar.*' ! -name '*.sig' -exec cp -t "$LOCAL" {} +
fi
if [ -n "$AUR" ]; then
  [ -n "$OWNER" ] || OWNER="$(id -u):$(id -g)"
  [ "${OWNER%:*}" != 0 ] || die "AUR packages are built as a normal user: run from your own account"
  BUILD="$WORK/aur"; rm -rf "$BUILD"; mkdir -p "$BUILD"; chown "$OWNER" "$BUILD"
  for p in $AUR; do
    echo "building $p from the AUR..."
    AS_OWNER=""; [ "$(id -u)" -ne 0 ] || AS_OWNER="sudo -u #${OWNER%:*} -H"
    $AS_OWNER bash -c 'set -e; cd "$1"; git clone --depth 1 "https://aur.archlinux.org/$2.git"; cd "$2"; PKGDEST="$1/done" makepkg -f --noconfirm' _ "$BUILD" "$p" || die "could not build $p (are base-devel and its build dependencies installed?)"
  done
  find "$BUILD/done" -name '*.pkg.tar.*' ! -name '*.sig' -exec cp -t "$LOCAL" {} +
fi
LOCAL_NAMES=""
shopt -s nullglob
LOCAL_FILES=("$LOCAL"/*.pkg.tar.*)
for f in "${LOCAL_FILES[@]}"; do
  n="$(pacman -Qpq "$f")" || die "not a package: $f"
  LOCAL_NAMES="$LOCAL_NAMES $n"
done
if [ "${#LOCAL_FILES[@]}" -gt 0 ]; then
  { echo; echo "# the image maker's package files"; printf '%s\n' $LOCAL_NAMES; } >> "$TARGET"
fi

repo_conf() { # file, repository name, folder, "online" to also use the mirrors
  { printf '[options]\nHoldPkg = pacman glibc\nArchitecture = auto\nSigLevel = Required DatabaseOptional\nLocalFileSigLevel = Optional\n'
    [ -z "$2" ] || printf '\n[%s]\nSigLevel = Optional TrustAll\nServer = file://%s\n' "$2" "$3"
    if [ "$4" = online ]; then printf '\n[core]\nInclude = /etc/pacman.d/mirrorlist\n\n[extra]\nInclude = /etc/pacman.d/mirrorlist\n'; fi
  } > "$1"
}
if [ "$OFFLINE" -eq 1 ]; then
  echo "fetching every package for installing without internet (several GB)..."
  REPO="$NACRE/repo"; DB="$WORK/offline-db"
  rm -rf "$DB"; mkdir -p "$REPO" "$DB"
  LIST="$(NACRE_PACKAGES="$TARGET" NACRE_PRESET="$NACRE/preset.json" "$SRC/glass-installer" --offline-packages)" || die "could not list the packages"
  if [ "${#LOCAL_FILES[@]}" -gt 0 ]; then
    repo-add -q "$LOCAL/nacre-local.db.tar.gz" "${LOCAL_FILES[@]}"
    repo_conf "$WORK/download.conf" nacre-local "$LOCAL" online
  else
    repo_conf "$WORK/download.conf" "" "" online
  fi
  # an empty package database makes pacman fetch every dependency too
  SANDBOX=""; [ "$ROOTLESS" -eq 0 ] || SANDBOX="--disable-sandbox"
  FETCH="$AS_ROOT pacman $SANDBOX --config $WORK/download.conf --dbpath $DB --cachedir $REPO --logfile $WORK/offline.log --noconfirm"
  $FETCH -Sy
  # what an earlier build or this computer already downloaded is taken from there (pacman checks each file)
  mkdir -p "$WORK/pkgcache" "$DB/empty"
  NEEDED="$($AS_ROOT pacman $SANDBOX --config "$WORK/download.conf" --dbpath "$DB" --cachedir "$DB/empty" --logfile "$WORK/offline.log" -Sp --print-format '%f' $LIST)" || die "could not work out which packages are needed"
  for f in $NEEDED; do
    for from in "$WORK/pkgcache" /var/cache/pacman/pkg; do
      if [ -f "$from/$f" ]; then
        $AS_ROOT cp -n "$from/$f" "$REPO/" || true
        [ -f "$from/$f.sig" ] && $AS_ROOT cp -n "$from/$f.sig" "$REPO/" || true
        break
      fi
    done
  done
  $FETCH -Sw $LIST
  for f in $NEEDED; do [ -f "$REPO/$f" ] && [ ! -f "$WORK/pkgcache/$f" ] && $AS_ROOT cp -n "$REPO/$f" "$WORK/pkgcache/" || true; done
  [ "${#LOCAL_FILES[@]}" -eq 0 ] || $AS_ROOT cp -n "${LOCAL_FILES[@]}" "$REPO/"
  PKGS=()
  for f in "$REPO"/*.pkg.tar.*; do [[ "$f" == *.sig ]] || PKGS+=("$f"); done
  $AS_ROOT repo-add -q "$REPO/nacre.db.tar.gz" "${PKGS[@]}"
  repo_conf "$NACRE/pacman-install.conf" nacre /usr/share/nacre/repo offline
elif [ "${#LOCAL_FILES[@]}" -gt 0 ]; then
  mkdir -p "$NACRE/local"
  cp "${LOCAL_FILES[@]}" "$NACRE/local/"
  repo-add -q "$NACRE/local/nacre-local.db.tar.gz" "$NACRE/local"/*.pkg.tar.*
  repo_conf "$NACRE/pacman-install.conf" nacre-local /usr/share/nacre/local online
fi
shopt -u nullglob

# --- boot menus: Nacre names and a serial console for testing/diagnostics
for f in "$PROFILE"/grub/grub.cfg "$PROFILE"/grub/loopback.cfg "$PROFILE"/syslinux/*.cfg; do
  [ -f "$f" ] || continue
  ENTRY="Nacre (live and installer)"; [ "$TYPE" = flash ] && ENTRY="Nacre (write to this computer)"
  sed -i -e "s/Arch Linux install medium/$ENTRY/g" -e "s/Arch Linux ([^)]*)/$ENTRY/g" -e 's/Arch Linux/Nacre/g' "$f"
  # straight to the loading screen; Esc at the menu's one-second wait still shows the other entries
  sed -i -e 's/^timeout=15$/timeout=1/' -e 's/^timeout_style=menu$/timeout_style=hidden/' -e 's/^TIMEOUT .*/TIMEOUT 30/' "$f"
  [ "$SERIAL" -eq 1 ] || sed -i -e 's|archisosearchuuid=%ARCHISO_UUID%|archisosearchuuid=%ARCHISO_UUID% quiet splash loglevel=3 rd.udev.log_level=3 vt.global_cursor_default=0|g' "$f"
  [ "$SERIAL" -eq 1 ] && sed -i -e 's|archisosearchuuid=%ARCHISO_UUID%|archisosearchuuid=%ARCHISO_UUID% console=tty0 console=ttyS0,115200|g' "$f"
  if [ "$TYPE" = flash ]; then
    sed -i -e 's|archisosearchuuid=%ARCHISO_UUID%|archisosearchuuid=%ARCHISO_UUID% nacre.mode=flash|g' -e 's|img_loop="${iso_path}"|img_loop="${iso_path}" nacre.mode=flash|g' "$f"
  fi
done

# a second entry with basic graphics, for screens that stay black
. "$ROOT/tools/iso/boot-entries.sh"
add_safe_graphics "$PROFILE"/grub/grub.cfg "$PROFILE"/grub/loopback.cfg "$PROFILE"/syslinux/*.cfg

# --- build (root needed)
echo "building the ISO into $OUT (this downloads packages and takes several minutes)..."
if [ "$ROOTLESS" -eq 1 ]; then
  # downloads go to a cache of our own (the system's is read too, if it has what is needed)
  mkdir -p "$WORK/pkgcache"
  sed -i "/^#\?CacheDir/d; s|^\[options\]|[options]\nCacheDir = $WORK/pkgcache/ /var/cache/pacman/pkg/|" "$PROFILE/pacman.conf"
  mkarchiso -v -w "$WORK/mkarchiso" -o "$OUT" "$PROFILE"
else
  $AS_ROOT mkarchiso -v -w "$WORK/mkarchiso" -o "$OUT" "$PROFILE"
  $AS_ROOT chown -R "${OWNER:-$(id -u):$(id -g)}" "$OUT" "$WORK" 2>/dev/null || true
fi
ls -lh "$OUT"/*.iso
