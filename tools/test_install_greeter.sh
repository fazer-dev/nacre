#!/usr/bin/env bash
# Tests tools/install-greeter.sh inside a scratch root (no root needed, nothing on the real system is touched).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
mkdir -p "$T/src" "$T/root/etc/greetd"
printf '#!/bin/sh\n' > "$T/src/glass-session"; cp "$T/src/glass-session" "$T/src/glass-greeter"; chmod +x "$T/src/"*
echo '[default_session]
command = "agreety"' > "$T/root/etc/greetd/config.toml"
fail() { echo "FAIL: $*" >&2; exit 1; }
S="$HERE/tools/install-greeter.sh"
out="$("$S" --check --root "$T/root")"; case "$out" in *missing*) ;; *) fail "check should report missing programs";; esac
"$S" --install --root "$T/root" --src "$T/src" >/dev/null || fail "install failed"
[ -x "$T/root/usr/local/bin/glass-greeter" ] || fail "greeter not installed"
grep -q "glass-greeter-managed" "$T/root/etc/greetd/config.toml" || fail "config not written"
grep -q "/usr/local/bin/glass-session --drm --kiosk --spawn /usr/local/bin/glass-greeter" "$T/root/etc/greetd/config.toml" || fail "paths not filled in"
ls "$T/root/etc/greetd/"config.toml.glass-backup-* >/dev/null 2>&1 || fail "the old config must be backed up"
"$S" --install --root "$T/root" --src "$T/src" >/dev/null || fail "second install failed"
[ "$(ls "$T/root/etc/greetd/" | grep -c backup)" = 1 ] || fail "re-installing must not back up our own config"
"$S" --uninstall --root "$T/root" >/dev/null || fail "uninstall failed"
grep -q 'agreety' "$T/root/etc/greetd/config.toml" || fail "the original config must be restored"
[ ! -e "$T/root/usr/local/bin/glass-greeter" ] || fail "greeter should be removed"
echo "install-greeter: all checks passed"
