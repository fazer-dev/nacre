#!/usr/bin/env bash
# Tests tools/install-session.sh and glass-start against throw-away directories. Never touches /usr or the real HOME.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
export HOME="$T/home"; mkdir -p "$HOME"
fail=0; ok() { echo "[PASS] $*"; }; bad() { echo "[FAIL] $*"; fail=1; }
check() { local n="$1"; shift; if "$@" >/dev/null 2>&1; then ok "$n"; else bad "$n"; fi; }
P="$T/prefix"
"$ROOT/tools/install.sh" --prefix "$P" >"$T/i" 2>&1 && ok "install into a temp prefix" || bad "install failed: $(cat "$T/i")"
S="$T/sessions"; mkdir -p "$S"; echo "[Desktop Entry]" > "$S/gnome.desktop"
"$ROOT/tools/install-session.sh" --sessions-dir "$S" --prefix "$P" >"$T/o1" 2>&1 && ok "registers the session entry" || bad "register failed: $(cat "$T/o1")"
check "entry is installed" test -f "$S/glass.desktop"
check "entry launches the starter with an absolute path" grep -qx "Exec=$P/bin/glass-start" "$S/glass.desktop"
check "other sessions untouched" test "$(cat "$S/gnome.desktop")" = "[Desktop Entry]"
if command -v desktop-file-validate >/dev/null; then check "entry validates as a desktop file" desktop-file-validate "$S/glass.desktop"; fi
"$ROOT/tools/install-session.sh" --sessions-dir "$S" --prefix "$P" --check >"$T/c" 2>&1; grep -q "(Glass)" "$T/c" && ok "--check reports it" || bad "--check: $(cat "$T/c")"
# never overwrite a foreign glass.desktop
S2="$T/sessions2"; mkdir -p "$S2"; echo "mine" > "$S2/glass.desktop"
"$ROOT/tools/install-session.sh" --sessions-dir "$S2" --prefix "$P" >"$T/o2" 2>&1 && bad "overwrote a foreign file" || { grep -q "not Glass's" "$T/o2" && ok "refuses to overwrite a foreign glass.desktop"; }
check "foreign file intact" test "$(cat "$S2/glass.desktop")" = "mine"
# without the starter installed it says what to do
"$ROOT/tools/install-session.sh" --sessions-dir "$T/s3" --prefix "$T/nowhere" >"$T/o3" 2>&1 && bad "registered without the starter" || { grep -q "run tools/install.sh first" "$T/o3" && ok "tells you to install first"; }
# the real system directory: not writable here, so it must say the exact sudo command and change nothing
"$ROOT/tools/install-session.sh" --system --prefix "$P" >"$T/o4" 2>&1; rc=$?
if [ -w /usr/share/wayland-sessions ] 2>/dev/null; then echo "[SKIP] /usr/share/wayland-sessions is writable here; not testing the system path"; else
  [ $rc -eq 3 ] && grep -q "sudo " "$T/o4" && ok "system install without root prints the exact sudo command and exits 3" || bad "system install without root: rc=$rc $(cat "$T/o4")"
  check "nothing was written to the system" test ! -e /usr/share/wayland-sessions/glass.desktop
fi
# uninstall removes only ours
"$ROOT/tools/install-session.sh" --sessions-dir "$S" --uninstall >"$T/o5" 2>&1 && ok "uninstall succeeds" || bad "uninstall failed: $(cat "$T/o5")"
check "entry removed, gnome untouched" test ! -e "$S/glass.desktop" -a -f "$S/gnome.desktop"
"$ROOT/tools/install-session.sh" --sessions-dir "$S2" --uninstall >"$T/o6" 2>&1 && bad "removed a foreign file" || ok "refuses to remove a file that is not Glass's"
# the starter: logs, sets the session environment, picks glass-session next to itself, forwards args
mkdir -p "$T/fake"; cat > "$T/fake/glass-session" <<'FAKE'
#!/bin/sh
echo "FAKE-SESSION args=$* type=$XDG_SESSION_TYPE desktop=$XDG_CURRENT_DESKTOP gdk=$GDK_BACKEND"
FAKE
chmod +x "$T/fake/glass-session"; cp "$ROOT/tools/glass-start" "$T/fake/glass-start"
DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent XDG_STATE_HOME="$T/state" "$T/fake/glass-start"; rc=$?
LOG="$T/state/glass-desktop/session.log"
[ $rc -eq 0 ] && ok "glass-start runs the session" || bad "glass-start rc=$rc"
check "starter passes --drm by default" grep -q "FAKE-SESSION args=--drm" "$LOG"
check "starter sets the Wayland session environment" grep -q "type=wayland desktop=Glass gdk=wayland,x11" "$LOG"
DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent XDG_STATE_HOME="$T/state" GLASS_SESSION_ARGS="--drm --cpu" "$T/fake/glass-start"
check "GLASS_SESSION_ARGS overrides the arguments" grep -q "FAKE-SESSION args=--drm --cpu" "$LOG"
check "the previous log is kept" test -f "$LOG.1"
exit $fail
