#!/usr/bin/env bash
# Install the Nacre login-screen theme for SDDM (the login manager many distributions use).
#   sudo tools/install-sddm-theme.sh --install                 copy the theme to /usr/share/sddm/themes/glass (it only appears in SDDM's theme list)
#   sudo tools/install-sddm-theme.sh --install --set-default   ... and make SDDM use it (writes /etc/sddm.conf.d/10-glass.conf)
#   sudo tools/install-sddm-theme.sh --uninstall               remove the theme and that config file (if it is ours)
#   tools/install-sddm-theme.sh --check                        what is installed
#   --root DIR                                                 act inside DIR instead of / (tests; no root needed)
# Try it without installing anything:  sddm-greeter-qt6 --test-mode --theme packaging/sddm/glass   (in a window)
# Nothing else is touched: your existing SDDM configuration files are never edited, and the .conf file written by
# --set-default is a separate drop-in that --uninstall removes.
set -euo pipefail
ROOT=""; ACTION=""; SETDEF=0
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
die() { echo "install-sddm-theme.sh: $*" >&2; exit 1; }
while [ $# -gt 0 ]; do
  case "$1" in
    --install) ACTION=install; shift ;;
    --uninstall) ACTION=uninstall; shift ;;
    --check) ACTION=check; shift ;;
    --set-default) SETDEF=1; shift ;;
    --root) ROOT="${2:?--root needs a directory}"; shift 2 ;;
    -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
[ -n "$ACTION" ] || { sed -n '2,10p' "$0"; exit 2; }
DEST="$ROOT/usr/share/sddm/themes/glass"; CONF="$ROOT/etc/sddm.conf.d/10-glass.conf"; MARK="# glass-sddm-theme-managed"
if [ "$ACTION" = check ]; then
  echo "SDDM:        $(command -v sddm >/dev/null 2>&1 && echo installed || echo 'not installed')"
  echo "Nacre theme: $([ -f "$DEST/Main.qml" ] && echo "installed ($DEST)" || echo 'not installed')"
  echo "In use:      $([ -f "$CONF" ] && grep -q "$MARK" "$CONF" && echo yes || echo no)"
  exit 0
fi
if [ -z "$ROOT" ] && [ "$(id -u)" -ne 0 ]; then echo "needs root. Run:  sudo $0 $*" >&2; exit 3; fi
if [ "$ACTION" = install ]; then
  [ -f "$HERE/packaging/sddm/glass/Main.qml" ] || die "packaging/sddm/glass is missing"
  if [ -e "$DEST" ] && [ ! -f "$DEST/.glass-managed" ]; then die "$DEST exists and is not ours; not touching it"; fi
  rm -rf -- "$DEST"; mkdir -p "$DEST"
  cp -r "$HERE/packaging/sddm/glass/." "$DEST/"
  touch "$DEST/.glass-managed"; chmod -R a+rX "$DEST"
  echo "installed the Nacre theme to $DEST"
  if [ "$SETDEF" -eq 1 ]; then
    if [ -e "$CONF" ] && ! grep -q "$MARK" "$CONF"; then die "$CONF exists and is not ours; not overwriting"; fi
    mkdir -p "$(dirname "$CONF")"
    printf '%s\n[Theme]\nCurrent=glass\n' "$MARK" > "$CONF"
    echo "SDDM will use it from the next login screen (log out to see it). Undo with: sudo $0 --uninstall"
  else
    echo "It is available in SDDM's theme list; add --set-default to make SDDM use it."
  fi
  exit 0
fi
[ -f "$CONF" ] && grep -q "$MARK" "$CONF" && rm -f -- "$CONF" && echo "removed $CONF"
[ -f "$DEST/.glass-managed" ] && rm -rf -- "$DEST" && echo "removed $DEST"
echo "done"
