#!/usr/bin/env bash
# Set up the Nacre login screen with greetd. This does NOT replace your current login manager: it installs the programs and
# greetd's configuration, and prints the one command that would switch over (you run it yourself, ideally from a text console).
#   tools/install-greeter.sh --check                       what is installed / missing
#   sudo tools/install-greeter.sh --install [--prefix /usr/local]   install glass-session, glass-greeter, glass-start + /etc/greetd/config.toml
#   sudo tools/install-greeter.sh --uninstall              remove them and put the previous greetd config back
#   --root DIR                                             act inside DIR instead of / (tests; no root needed)
# An existing /etc/greetd/config.toml is backed up first (config.toml.glass-backup-<time>) and restored by --uninstall.
set -euo pipefail
PREFIX=/usr/local; ROOT=""; ACTION=""
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$HERE/target/release"
die() { echo "install-greeter.sh: $*" >&2; exit 1; }
while [ $# -gt 0 ]; do
  case "$1" in
    --check) ACTION=check; shift ;;
    --install) ACTION=install; shift ;;
    --uninstall) ACTION=uninstall; shift ;;
    --prefix) PREFIX="${2:?--prefix needs a directory}"; shift 2 ;;
    --root) ROOT="${2:?--root needs a directory}"; shift 2 ;;
    --src) SRC="${2:?--src needs a directory}"; shift 2 ;;
    -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
[ -n "$ACTION" ] || { sed -n '2,9p' "$0"; exit 2; }
case "$PREFIX" in /*) ;; *) die "--prefix must be an absolute path" ;; esac
BIN="$ROOT$PREFIX/bin"; CONF_DIR="$ROOT/etc/greetd"; CONF="$CONF_DIR/config.toml"
MARK="# glass-greeter-managed"

if [ "$ACTION" = check ]; then
  echo "greetd:           $(command -v greetd >/dev/null 2>&1 && echo installed || echo 'NOT installed (install the greetd package first)')"
  echo "greeter user:     $(getent passwd greeter >/dev/null && echo present || echo 'missing (the greetd package normally creates it)')"
  for b in glass-session glass-greeter glass-start; do echo "$b: $([ -x "$BIN/$b" ] && echo "$BIN/$b" || echo missing)"; done
  echo "greetd config:    $([ -f "$CONF" ] && { grep -q "$MARK" "$CONF" && echo 'Nacre login screen' || echo 'someone else'"'"'s config'; } || echo none)"
  dm="$(readlink "$ROOT/etc/systemd/system/display-manager.service" 2>/dev/null | xargs -r basename 2>/dev/null || true)"
  echo "login manager now: ${dm:-none}"
  exit 0
fi
if [ -z "$ROOT" ] && [ "$(id -u)" -ne 0 ]; then echo "needs root. Run:  sudo $0 $*" >&2; exit 3; fi

if [ "$ACTION" = install ]; then
  for b in glass-session glass-greeter; do [ -x "$SRC/$b" ] || die "$SRC/$b not found - build first: cargo build --release"; done
  [ -x "$HERE/tools/glass-start" ] || die "tools/glass-start missing"
  if [ -z "$ROOT" ]; then command -v greetd >/dev/null 2>&1 || die "greetd is not installed (e.g. 'pacman -S greetd' or 'dnf install greetd')"; fi
  mkdir -p "$BIN" "$CONF_DIR"
  install -m 0755 "$SRC/glass-session" "$BIN/glass-session"
  install -m 0755 "$SRC/glass-greeter" "$BIN/glass-greeter"
  install -m 0755 "$HERE/tools/glass-start" "$BIN/glass-start"
  if [ -f "$CONF" ] && ! grep -q "$MARK" "$CONF"; then
    b="$CONF.glass-backup-$(date +%Y%m%d%H%M%S)"; cp -p -- "$CONF" "$b"; echo "backed up the existing config to $b"
  fi
  { echo "$MARK"; sed "s|@BINDIR@|$PREFIX/bin|g" "$HERE/tools/greetd/config.toml"; } > "$CONF"
  chmod 0644 "$CONF"
  echo "installed: $BIN/{glass-session,glass-greeter,glass-start} and $CONF"
  echo
  echo "Nothing about your current login screen has changed yet. To switch to the Nacre login screen, from a text console run:"
  echo "    sudo systemctl disable <your current manager, e.g. sddm>.service && sudo systemctl enable greetd.service"
  echo "and reboot. To go back: re-enable your old manager and disable greetd."
  exit 0
fi

# uninstall
rm -f -- "$BIN/glass-greeter"
if [ -f "$CONF" ] && grep -q "$MARK" "$CONF"; then
  last="$(ls -1 "$CONF".glass-backup-* 2>/dev/null | tail -1 || true)"
  if [ -n "$last" ]; then mv -f -- "$last" "$CONF"; echo "restored $last -> $CONF"; else rm -f -- "$CONF"; echo "removed $CONF"; fi
fi
echo "removed glass-greeter (glass-session and glass-start were left in place: other things may use them)"
