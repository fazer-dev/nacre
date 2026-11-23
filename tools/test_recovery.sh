#!/usr/bin/env bash
# End-to-end recovery behaviour of the real binaries against a throw-away HOME. Needs: cargo build --release.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; BIN="$ROOT/target/release"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
export HOME="$T/home"; export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-$T/run}"; mkdir -p "$HOME/.config/glass-desktop" "$XDG_RUNTIME_DIR"
S="$HOME/.config/glass-desktop/settings.json"; fail=0
ok() { echo "[PASS] $*"; }; bad() { echo "[FAIL] $*"; fail=1; }
sess() { "$BIN/glass-session" --headless --seconds 1 --socket "glass-rec-$$-$1" "${@:2}" 2>&1; }

printf 'garbage{{ not json' > "$S"
out="$(sess a)"
echo "$out" | grep -q "corrupt" && ok "corrupt settings are reported to the user: $(echo "$out" | grep corrupt | cut -c1-110)" || bad "no notice for corrupt settings: $out"
bk="$(ls "$HOME/.config/glass-desktop"/settings.json.corrupt-* 2>/dev/null | head -1)"
[ -n "$bk" ] && [ "$(cat "$bk")" = "garbage{{ not json" ] && ok "the corrupt file was preserved byte-for-byte as a backup" || bad "no faithful backup"
echo "$out" | grep -q "^WAYLAND_DISPLAY=" && ok "and the session still started with defaults" || bad "session did not start"

echo '{"accent":3,"future_key":"keep"}' > "$S"
out="$(sess b --reset-settings)"
echo "$out" | grep -q "settings reset; previous file kept as" && ok "--reset-settings reports where the old file went" || bad "--reset-settings output: $out"
bk2="$(ls "$HOME/.config/glass-desktop"/settings.json.bak-* 2>/dev/null | head -1)"
[ -n "$bk2" ] && grep -q future_key "$bk2" && [ ! -e "$S" ] && ok "--reset-settings moved the old file to a .bak (nothing deleted)" || bad "reset did not preserve the file"
out="$(sess c --reset-settings)"
echo "$out" | grep -q "no settings file to reset" && ok "--reset-settings with no file is harmless" || bad "unexpected: $out"
"$BIN/glass-shell" --reset-settings --help >/dev/null 2>&1 && ok "glass-shell --help short-circuits before anything else" || bad "glass-shell --help failed"
exit $fail
