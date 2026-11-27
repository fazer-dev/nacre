#!/usr/bin/env bash
# Checks the session starter's crash handling with a stand-in session program. Touches only a temporary directory.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
fail=0
ok()  { echo "[PASS] $*"; }
bad() { echo "[FAIL] $*"; fail=1; }
cp "$HERE/glass-start" "$T/glass-start"
# the stand-in exits with the next status listed in "plan", and records how it was called
cat > "$T/glass-session" <<'STUB'
#!/bin/sh
d="$(dirname "$0")"
echo "$*" >> "$d/calls"
n=$(wc -l < "$d/calls")
status=$(sed -n "${n}p" "$d/plan")
exit "${status:-0}"
STUB
chmod +x "$T/glass-start" "$T/glass-session"
run() { # plan...
  printf '%s\n' "$@" > "$T/plan"; : > "$T/calls"; rm -rf "$T/state"
  env -u GLASS_SESSION_ARGS XDG_STATE_HOME="$T/state" DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent GLASS_RESTART_PAUSE=0 "$T/glass-start" >/dev/null 2>&1
  status=$?
}
calls() { wc -l < "$T/calls"; }
run 0; [ "$status" = 0 ] && [ "$(calls)" = 1 ] && ok "logging out ends the session" || bad "logout: status $status, $(calls) runs"
run 1; [ "$status" = 1 ] && [ "$(calls)" = 1 ] && ok "a start-up error is not retried" || bad "error: $status, $(calls)"
run 143; [ "$status" = 143 ] && [ "$(calls)" = 1 ] && ok "being terminated is not retried" || bad "term: $status, $(calls)"
run 101 0; [ "$status" = 0 ] && [ "$(calls)" = 2 ] && ok "a panic restarts the desktop" || bad "panic: $status, $(calls)"
sed -n 1p "$T/calls" | grep -qx -- "--drm" && sed -n 2p "$T/calls" | grep -qx -- "--drm --cpu" && ok "an early crash falls back to the software renderer" || bad "arguments: $(tr '\n' '|' < "$T/calls")"
run 139 139 139 139 139; [ "$status" = 139 ] && [ "$(calls)" = 4 ] && ok "it gives up after three restarts" || bad "loop: $status, $(calls)"
grep -q "giving up" "$T/state/glass-desktop/session.log" && ok "and says so in the log" || bad "no log line"
exit $fail
