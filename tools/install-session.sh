#!/usr/bin/env bash
# Register (or remove) Glass as a selectable session in the display manager (GDM, SDDM, greetd/tuigreet, ly, ...).
# This is the only step that touches the system: it copies ONE file, glass.desktop, into a wayland-sessions directory.
# Nothing else is changed (no display-manager configuration, no existing session, no bootloader).
#
#   tools/install-session.sh --system [--prefix DIR]        install /usr/share/wayland-sessions/glass.desktop (needs root)
#   tools/install-session.sh --system --uninstall           remove it again (only if it is ours)
#   tools/install-session.sh --sessions-dir DIR ...         use another directory (tests, /usr/local/share/wayland-sessions)
#   tools/install-session.sh --check                        report what is installed and whether the starter works
# --prefix is where `tools/install.sh` put Glass (default ~/.local). Run tools/install.sh first.
set -euo pipefail
PREFIX="${HOME}/.local"
SESSIONS_DIR="/usr/share/wayland-sessions"
ACTION=install
SYSTEM=0
die() { echo "install-session.sh: $*" >&2; exit 1; }
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?--prefix needs a directory}"; shift 2 ;;
    --sessions-dir) SESSIONS_DIR="${2:?--sessions-dir needs a directory}"; SYSTEM=1; shift 2 ;;
    --system) SYSTEM=1; shift ;;
    --uninstall) ACTION=uninstall; shift ;;
    --check) ACTION=check; shift ;;
    -h|--help) sed -n '2,11p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
case "$PREFIX" in /*) ;; *) die "--prefix must be an absolute path" ;; esac
TARGET="$SESSIONS_DIR/glass.desktop"
START="$PREFIX/bin/glass-start"
ENTRY_SRC="$PREFIX/share/wayland-sessions/glass.desktop"
ours() { [ -f "$1" ] && grep -qx 'X-Glass-Managed=true' "$1"; }

if [ "$ACTION" = check ]; then
  echo "starter:        $([ -x "$START" ] && echo "$START (ok)" || echo "missing - run tools/install.sh")"
  echo "session entry:  $([ -f "$TARGET" ] && { ours "$TARGET" && echo "$TARGET (Glass)" || echo "$TARGET exists but is not Glass's"; } || echo "not registered ($TARGET)")"
  echo "other sessions: $(ls "$SESSIONS_DIR" 2>/dev/null | tr '\n' ' ')"
  exit 0
fi
[ "$SYSTEM" -eq 1 ] || die "pick where to register: --system (default /usr/share/wayland-sessions) or --sessions-dir DIR"

if [ "$ACTION" = uninstall ]; then
  if [ ! -e "$TARGET" ]; then echo "nothing to remove: $TARGET does not exist"; exit 0; fi
  ours "$TARGET" || die "$TARGET exists but was not installed by Glass; leaving it alone"
  if [ ! -w "$SESSIONS_DIR" ]; then echo "need root to modify $SESSIONS_DIR. Run:  sudo $0 --system --uninstall" >&2; exit 3; fi
  rm -f -- "$TARGET"; echo "removed $TARGET (other sessions untouched)"; exit 0
fi

[ -x "$START" ] || die "$START not found - run tools/install.sh first (it installs glass-start)"
[ -f "$ENTRY_SRC" ] || die "$ENTRY_SRC not found - run tools/install.sh first"
if [ -e "$TARGET" ] && ! ours "$TARGET"; then die "$TARGET already exists and is not Glass's; not overwriting"; fi
if [ ! -d "$SESSIONS_DIR" ]; then
  [ -w "$(dirname "$SESSIONS_DIR")" ] || { echo "need root to create $SESSIONS_DIR. Run:  sudo $0 --system --prefix $PREFIX" >&2; exit 3; }
  mkdir -p -- "$SESSIONS_DIR"
fi
if [ ! -w "$SESSIONS_DIR" ]; then
  echo "need root to write into $SESSIONS_DIR. Run exactly this:" >&2
  echo "  sudo $0 --system --prefix $PREFIX" >&2
  exit 3
fi
install -m 0644 "$ENTRY_SRC" "$TARGET"
echo "registered $TARGET -> $START"
echo "log out, pick \"Glass\" in the session menu (the gear/session selector on the login screen) and log in."
echo "If Glass cannot start, the login screen returns; the reason is in ~/.local/state/glass-desktop/session.log"
