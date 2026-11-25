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
echo "install-sddm-theme: all checks passed"
