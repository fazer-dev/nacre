#!/usr/bin/env bash
# Tests tools/install-sddm-theme.sh in a scratch root (nothing on the real system is touched).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
S="$HERE/tools/install-sddm-theme.sh"; fail() { echo "FAIL: $*" >&2; exit 1; }
mkdir -p "$T/etc/sddm.conf.d"; echo '[Theme]
Current=breeze' > "$T/etc/sddm.conf.d/kde.conf"
"$S" --install --root "$T" >/dev/null || fail "install"
[ -f "$T/usr/share/sddm/themes/glass/Main.qml" ] && [ -f "$T/usr/share/sddm/themes/glass/background.jpg" ] || fail "theme files"
# without this SDDM starts its Qt 5 greeter, which Nacre computers do not have: a black screen instead of a login
grep -qx 'QtVersion=6' "$T/usr/share/sddm/themes/glass/metadata.desktop" || fail "the theme must ask for the Qt 6 greeter"
[ ! -e "$T/etc/sddm.conf.d/10-glass.conf" ] || fail "the theme must not become the default without --set-default"
"$S" --install --set-default --root "$T" >/dev/null || fail "set default"
grep -q "Current=glass" "$T/etc/sddm.conf.d/10-glass.conf" || fail "default config"
grep -q "Current=breeze" "$T/etc/sddm.conf.d/kde.conf" || fail "other SDDM config files must be left alone"
out="$("$S" --check --root "$T")"; case "$out" in *"In use:      yes"*) ;; *) fail "check";; esac
"$S" --uninstall --root "$T" >/dev/null || fail "uninstall"
[ ! -e "$T/usr/share/sddm/themes/glass" ] && [ ! -e "$T/etc/sddm.conf.d/10-glass.conf" ] || fail "uninstall leftovers"
[ -f "$T/etc/sddm.conf.d/kde.conf" ] || fail "uninstall removed someone else's file"
mkdir -p "$T/usr/share/sddm/themes/glass"; echo x > "$T/usr/share/sddm/themes/glass/mine"
if "$S" --install --root "$T" >/dev/null 2>&1; then fail "must refuse to replace a theme directory that is not ours"; fi
if command -v sddm-greeter-qt6 >/dev/null; then
  # the greeter keeps running when the theme loads; anything it cannot load it says
  rc=0; log="$(QT_QPA_PLATFORM=offscreen timeout 6 sddm-greeter-qt6 --test-mode --theme "$HERE/packaging/sddm/glass" 2>&1)" || rc=$?
  [ "$rc" -eq 124 ] || fail "the greeter stopped by itself ($rc)"
  if echo "$log" | grep -E 'qml:.*Error|\.qml:[0-9]+.*(Error|not defined|unavailable)'; then fail "the theme has errors"; fi
fi
echo "install-sddm-theme: all checks passed"
