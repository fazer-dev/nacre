#!/usr/bin/env bash
# Install or uninstall Nacre Desktop into a prefix. Default prefix: ~/.local (no root needed).
#   tools/install.sh [--prefix DIR] [--src target/release]           install (also upgrades in place)
#   tools/install.sh [--prefix DIR] --uninstall                       remove exactly what was installed
# Safety: only files listed in <prefix>/share/glass-desktop/install-manifest.txt are ever removed; existing files that
# are not ours are never overwritten; user settings/data (~/.config/glass-desktop, ~/.local/share/glass-desktop) are never touched.
# System prefixes (/usr, /opt, /etc, /) are refused unless --allow-system is given (and need root anyway).
# NOTE: this installs the shell, the compositor (nested or bare-metal), glass-start and the session entry TEMPLATE under
# <prefix>/share/wayland-sessions. Registering Nacre with the login manager (a file in /usr/share/wayland-sessions) is a
# separate, privileged step: tools/install-session.sh --system (it tells you the exact sudo command).
set -euo pipefail

PREFIX="${HOME}/.local"
SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/target/release"
ACTION=install
ALLOW_SYSTEM=0
die() { echo "install.sh: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?--prefix needs a directory}"; shift 2 ;;
    --src) SRC="${2:?--src needs a directory}"; shift 2 ;;
    --uninstall) ACTION=uninstall; shift ;;
    --allow-system) ALLOW_SYSTEM=1; shift ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done

case "$PREFIX" in /*) ;; *) die "--prefix must be an absolute path (got '$PREFIX')" ;; esac
PREFIX="${PREFIX%/}"; [ -n "$PREFIX" ] || PREFIX="/"
if [ "$ALLOW_SYSTEM" -eq 0 ]; then
  case "$PREFIX" in
    /|/usr|/usr/*|/opt|/opt/*|/etc|/etc/*|/bin|/sbin|/lib|/lib64|/boot|/var|/var/*|/root|/sys|/proc|/dev)
      die "refusing system prefix '$PREFIX' without --allow-system (this script is meant for a user prefix; nothing was changed)" ;;
  esac
fi

MANIFEST="$PREFIX/share/glass-desktop/install-manifest.txt"
BINS="glass-clocks glass-calc glass-keyring glass-welcome glass-remote glass-ssh glass-sync glass-sound-studio glass-firewall glass-iso-builder glass-installer glass-recovery glass-claude glass-print glass-software glass-feedback glass-shell glass-session glass-files glass-photos glass-reader glass-editor glass-calendar glass-markdown"

owned_by_manifest() { [ -f "$MANIFEST" ] && grep -qxF "F $1" "$MANIFEST"; }

if [ "$ACTION" = uninstall ]; then
  [ -f "$MANIFEST" ] || { echo "nothing to uninstall: no manifest at $MANIFEST"; exit 0; }
  while IFS= read -r line; do
    case "$line" in F\ *) f="${line#F }"; case "$f" in "$PREFIX"/*) rm -f -- "$f" ;; *) echo "skipping unexpected path $f" >&2 ;; esac ;; esac
  done < "$MANIFEST"
  # remove directories we created, deepest first, only if empty
  grep '^D ' "$MANIFEST" | sed 's/^D //' | awk '{print length($0) " " $0}' | sort -rn | cut -d' ' -f2- | while IFS= read -r d; do
    case "$d" in "$PREFIX"/*) rmdir -- "$d" 2>/dev/null || true ;; esac
  done
  rm -f -- "$MANIFEST"
  rmdir -- "$PREFIX/share/glass-desktop" 2>/dev/null || true
  echo "uninstalled from $PREFIX (settings and notes were not touched)"
  exit 0
fi

# ---- install
for b in $BINS; do [ -x "$SRC/$b" ] || die "missing $SRC/$b - build first: cargo build --release"; done
DOCS_SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
declare -a FILES=("bin/glass-clocks" "share/applications/glass-clocks.desktop" "bin/glass-calc" "share/applications/glass-calc.desktop" "bin/glass-keyring" "share/applications/glass-keyring.desktop" "bin/glass-welcome" "share/applications/glass-welcome.desktop" "bin/glass-remote" "share/applications/glass-remote.desktop" "bin/glass-ssh" "share/applications/glass-ssh.desktop" "bin/glass-sync" "share/applications/glass-sync.desktop" "bin/glass-sound-studio" "share/applications/glass-sound-studio.desktop" "bin/glass-firewall" "share/applications/glass-firewall.desktop" "bin/glass-iso-builder" "share/applications/glass-iso-builder.desktop" "bin/glass-installer" "bin/glass-recovery" "bin/glass-claude" "share/applications/glass-claude.desktop" "bin/glass-print" "share/applications/glass-print.desktop" "bin/glass-software" "share/applications/glass-software.desktop" "bin/glass-feedback" "share/applications/glass-feedback.desktop" "bin/glass-shell" "bin/glass-session" "bin/glass-files" "bin/glass-photos" "bin/glass-reader" "share/applications/glass-reader.desktop" "bin/glass-editor" "share/applications/glass-editor.desktop" "bin/glass-calendar" "share/applications/glass-calendar.desktop" "bin/glass-markdown" "share/applications/glass-markdown.desktop" "share/applications/glass-desktop.desktop" "share/applications/glass-files.desktop" "share/applications/glass-photos.desktop" "share/applications/glass-viewer.desktop" "share/doc/glass-desktop/README.md" "share/glass-desktop/source-path" "bin/nacre-source" "bin/nacre-welcome-system" "bin/nacre-login-wallpaper" "share/glass-desktop/version" "share/doc/glass-desktop/UX.md" "bin/glass-start" "bin/glass-useradd" "bin/glass-install-session" "share/wayland-sessions/glass.desktop" "share/xdg-desktop-portal/portals/glass.portal" "share/xdg-desktop-portal/portals/glass-files.portal" "share/xdg-desktop-portal/glass-portals.conf")
# the 4K wallpapers that ship with Glass (the user adds their own under ~/.local/share/glass-desktop/wallpapers)
WALLS=()
if [ -d "$DOCS_SRC/assets/wallpapers" ]; then
  while IFS= read -r f; do WALLS+=("$f"); FILES+=("share/glass-desktop/wallpapers/$f"); done < <(cd "$DOCS_SRC/assets/wallpapers" && find . -type f -name '*.jpg' | sed 's|^\./||' | sort)
fi

# what the ISO Creator builds images from
KIT=()
while IFS= read -r f; do KIT+=("$f"); FILES+=("share/glass-desktop/kit/$f"); done < <(cd "$DOCS_SRC" && { find tools/iso tools/glass-start tools/glass-useradd tools/nacre-source tools/nacre-welcome-system tools/nacre-login-wallpaper packaging assets -type f ! -path '*/__pycache__/*' ! -path 'assets/wallpapers/*'; echo README.md; echo crates/glass-installer/packages-target.txt; } | sort)

FILES+=("share/glass-desktop/kit/assets/wallpapers")

# refuse to overwrite anything that is not ours
for rel in "${FILES[@]}"; do
  t="$PREFIX/$rel"
  if [ -e "$t" ] && ! owned_by_manifest "$t"; then die "$t already exists and was not installed by Glass; not overwriting (nothing was changed)"; fi
done

declare -a CREATED_DIRS=()
mk() { # mkdir -p, remembering each directory we actually create
  local d="$1" parts=() cur
  while [ ! -d "$d" ] && [ "$d" != "/" ]; do parts=("$d" "${parts[@]}"); d="$(dirname "$d")"; done
  for cur in "${parts[@]}"; do mkdir -- "$cur"; CREATED_DIRS+=("$cur"); done
}
# keep directories recorded by an earlier install so upgrades do not forget them
if [ -f "$MANIFEST" ]; then while IFS= read -r l; do case "$l" in D\ *) CREATED_DIRS+=("${l#D }") ;; esac; done < "$MANIFEST"; fi

mk "$PREFIX/bin"; mk "$PREFIX/share/wayland-sessions"; mk "$PREFIX/share/applications"; mk "$PREFIX/share/doc/glass-desktop"; mk "$PREFIX/share/glass-desktop"
install -m 0755 "$SRC/glass-shell" "$PREFIX/bin/glass-shell"
install -m 0755 "$SRC/glass-session" "$PREFIX/bin/glass-session"
install -m 0755 "$SRC/glass-files" "$PREFIX/bin/glass-files"
install -m 0755 "$SRC/glass-photos" "$PREFIX/bin/glass-photos"
install -m 0755 "$SRC/glass-reader" "$PREFIX/bin/glass-reader"
install -m 0755 "$SRC/glass-editor" "$PREFIX/bin/glass-editor"
install -m 0755 "$SRC/glass-calendar" "$PREFIX/bin/glass-calendar"
install -m 0755 "$SRC/glass-clocks" "$PREFIX/bin/glass-clocks"
install -m 0755 "$SRC/glass-calc" "$PREFIX/bin/glass-calc"
install -m 0755 "$SRC/glass-keyring" "$PREFIX/bin/glass-keyring"
install -m 0755 "$SRC/glass-welcome" "$PREFIX/bin/glass-welcome"
install -m 0755 "$SRC/glass-remote" "$PREFIX/bin/glass-remote"
install -m 0755 "$SRC/glass-ssh" "$PREFIX/bin/glass-ssh"
install -m 0755 "$SRC/glass-sync" "$PREFIX/bin/glass-sync"
install -m 0755 "$SRC/glass-sound-studio" "$PREFIX/bin/glass-sound-studio"
install -m 0755 "$SRC/glass-firewall" "$PREFIX/bin/glass-firewall"
install -m 0755 "$SRC/glass-iso-builder" "$PREFIX/bin/glass-iso-builder"
install -m 0755 "$SRC/glass-installer" "$PREFIX/bin/glass-installer"
install -m 0755 "$SRC/glass-recovery" "$PREFIX/bin/glass-recovery"
install -m 0755 "$SRC/glass-claude" "$PREFIX/bin/glass-claude"
install -m 0755 "$SRC/glass-print" "$PREFIX/bin/glass-print"
install -m 0755 "$SRC/glass-software" "$PREFIX/bin/glass-software"
install -m 0755 "$SRC/glass-feedback" "$PREFIX/bin/glass-feedback"
install -m 0755 "$SRC/glass-markdown" "$PREFIX/bin/glass-markdown"
install -m 0755 "$DOCS_SRC/tools/glass-start" "$PREFIX/bin/glass-start"
install -m 0755 "$DOCS_SRC/tools/glass-useradd" "$PREFIX/bin/glass-useradd"
install -m 0755 "$DOCS_SRC/tools/install-session.sh" "$PREFIX/bin/glass-install-session"
sed "s|@BINDIR@|$PREFIX/bin|g" "$DOCS_SRC/packaging/wayland-sessions/glass.desktop" > "$PREFIX/share/wayland-sessions/glass.desktop"
chmod 0644 "$PREFIX/share/wayland-sessions/glass.desktop"
# Glass's applications: their desktop entries come from packaging/ with the real binary path filled in
for a in glass-clocks glass-calc glass-keyring glass-welcome glass-remote glass-ssh glass-sync glass-sound-studio glass-firewall glass-iso-builder glass-claude glass-print glass-software glass-feedback glass-files glass-photos glass-viewer glass-reader glass-editor glass-calendar glass-markdown; do
  sed "s|@BINDIR@|$PREFIX/bin|" "$DOCS_SRC/packaging/applications/$a.desktop" > "$PREFIX/share/applications/$a.desktop"
  chmod 0644 "$PREFIX/share/applications/$a.desktop"
done
install -m 0644 "$DOCS_SRC/README.md" "$PREFIX/share/doc/glass-desktop/README.md"
install -m 0644 "$DOCS_SRC/docs/UX.md" "$PREFIX/share/doc/glass-desktop/UX.md"
# where this copy was built from, so that Claude Studio can work on it ("Improve Nacre")
printf '%s\n' "$DOCS_SRC" > "$PREFIX/share/glass-desktop/source-path"
# getting and sending changes through a shared repository; and which commit this copy was built from
install -m 0755 "$DOCS_SRC/tools/nacre-source" "$PREFIX/bin/nacre-source"
install -m 0755 "$DOCS_SRC/tools/nacre-welcome-system" "$PREFIX/bin/nacre-welcome-system"
install -m 0755 "$DOCS_SRC/tools/nacre-login-wallpaper" "$PREFIX/bin/nacre-login-wallpaper"
{ git -C "$DOCS_SRC" rev-parse HEAD 2>/dev/null || echo unknown; } > "$PREFIX/share/glass-desktop/version"
# screen sharing: tell xdg-desktop-portal that Nacre provides the ScreenCast portal
mk "$PREFIX/share/xdg-desktop-portal/portals"
install -m 0644 "$DOCS_SRC/packaging/portal/glass.portal" "$PREFIX/share/xdg-desktop-portal/portals/glass.portal"
install -m 0644 "$DOCS_SRC/packaging/portal/glass-files.portal" "$PREFIX/share/xdg-desktop-portal/portals/glass-files.portal"
install -m 0644 "$DOCS_SRC/packaging/portal/glass-portals.conf" "$PREFIX/share/xdg-desktop-portal/glass-portals.conf"
for f in "${KIT[@]}"; do
  mk "$PREFIX/share/glass-desktop/kit/$(dirname "$f")"
  m=0644; [ -x "$DOCS_SRC/$f" ] && m=0755
  install -m "$m" "$DOCS_SRC/$f" "$PREFIX/share/glass-desktop/kit/$f"
done
# the kit's wallpapers are the installed ones
mk "$PREFIX/share/glass-desktop/kit/assets"
ln -sfn ../../wallpapers "$PREFIX/share/glass-desktop/kit/assets/wallpapers"
for f in "${WALLS[@]}"; do
  mk "$PREFIX/share/glass-desktop/wallpapers/$(dirname "$f")"
  install -m 0644 "$DOCS_SRC/assets/wallpapers/$f" "$PREFIX/share/glass-desktop/wallpapers/$f"
done
cat > "$PREFIX/share/applications/glass-desktop.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Nacre Desktop (nested session)
Comment=Run the Nacre desktop in a window; applications connect to it as Wayland clients
Exec=$PREFIX/bin/glass-session
Terminal=false
Categories=System;
DESKTOP

tmp="$(mktemp "$PREFIX/share/glass-desktop/.manifest.XXXXXX")"
{ for rel in "${FILES[@]}"; do echo "F $PREFIX/$rel"; done
  printf '%s\n' "${CREATED_DIRS[@]}" | awk 'NF && !seen[$0]++ {print "D " $0}'
} > "$tmp"
mv -- "$tmp" "$MANIFEST"
echo "installed to $PREFIX: run '$PREFIX/bin/glass-session' (nested) - your settings in ~/.config/glass-desktop are preserved"
