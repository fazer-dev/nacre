#!/usr/bin/env bash
# Tests tools/install.sh against throw-away prefixes and a throw-away HOME. Never touches the real system.
# Needs: cargo build --release (binaries in target/release).
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
INSTALL="$ROOT/tools/install.sh"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
export HOME="$T/home"; mkdir -p "$HOME/.config/glass-desktop" "$HOME/.local/share/glass-desktop"
echo '{"accent":2}' > "$HOME/.config/glass-desktop/settings.json"; echo "my note" > "$HOME/.local/share/glass-desktop/n.txt"
SETTINGS_SUM="$(sha256sum "$HOME/.config/glass-desktop/settings.json" | cut -d' ' -f1)"
fail=0
ok()   { echo "[PASS] $*"; }
bad()  { echo "[FAIL] $*"; fail=1; }
check() { local name="$1"; shift; if "$@" >/dev/null 2>&1; then ok "$name"; else bad "$name"; fi; }

P="$T/prefix"; mkdir -p "$P/bin" "$P/share/applications"
echo "keep me" > "$P/bin/unrelated"; echo "[Desktop Entry]" > "$P/share/applications/other.desktop"

"$INSTALL" --prefix "$P" >"$T/out" 2>&1; rc=$?
[ $rc -eq 0 ] && ok "install into a temp prefix succeeds" || { bad "install failed: $(cat "$T/out")"; }
check "binaries installed and executable" test -x "$P/bin/glass-shell" -a -x "$P/bin/glass-session" -a -x "$P/bin/glass-files"
check "desktop entry points at the installed binary" grep -qx "Exec=$P/bin/glass-session" "$P/share/applications/glass-desktop.desktop"
check "docs installed" test -f "$P/share/doc/glass-desktop/UX.md"
# the programs and files, plus every shipped wallpaper
KITN=$(( $(cd "$(dirname "$0")/.." && find tools/iso tools/glass-start tools/glass-useradd tools/nacre-source tools/nacre-welcome-system tools/nacre-login-wallpaper packaging assets -type f ! -path '*/__pycache__/*' ! -path 'assets/wallpapers/*' | wc -l) + 3 ))
N=$((60 + KITN + $(find "$(dirname "$0")/../assets/wallpapers" -name '*.jpg' | wc -l)))
check "manifest lists $N files" test "$(grep -c '^F ' "$P/share/glass-desktop/install-manifest.txt")" -eq "$N"
check "the sync tool and the built commit are installed" test -x "$P/bin/nacre-source" -a -s "$P/share/glass-desktop/version"
check "the source folder is noted for Claude Studio" grep -qx "$(cd "$(dirname "$0")/.." && pwd)" "$P/share/glass-desktop/source-path"
check "session starter installed and executable" test -x "$P/bin/glass-start"
check "session entry template points at the installed starter" grep -qx "Exec=$P/bin/glass-start" "$P/share/wayland-sessions/glass.desktop"
check "Files has its own desktop entry pointing at its binary" grep -qx "Exec=$P/bin/glass-files %U" "$P/share/applications/glass-files.desktop"
check "Files declares its window class for dock matching" grep -qx "StartupWMClass=glass-files" "$P/share/applications/glass-files.desktop"
check "Photos and the Image Viewer have desktop entries pointing at the binary" grep -qx "Exec=$P/bin/glass-photos --view %f" "$P/share/applications/glass-viewer.desktop"
check "the Image Viewer takes GIFs" grep -q "^MimeType=.*image/gif;" "$P/share/applications/glass-viewer.desktop"
check "the Reader has a desktop entry for Markdown" grep -qx "Exec=$P/bin/glass-reader %F" "$P/share/applications/glass-reader.desktop"
"$P/bin/glass-reader" --help >"$T/rhelp" 2>&1 && grep -q "glass-reader" "$T/rhelp" && ok "installed glass-reader --help works" || bad "glass-reader --help failed"
check "the Editor has a desktop entry for text" grep -qx "Exec=$P/bin/glass-editor %F" "$P/share/applications/glass-editor.desktop"
"$P/bin/glass-editor" --help >"$T/ehelp" 2>&1 && grep -q "glass-editor" "$T/ehelp" && ok "installed glass-editor --help works" || bad "glass-editor --help failed"
check "the Calendar has a desktop entry" grep -qx "Exec=$P/bin/glass-calendar" "$P/share/applications/glass-calendar.desktop"
check "glass-feedback is installed with its entry" test -x "$P/bin/glass-feedback" -a -f "$P/share/applications/glass-feedback.desktop"
check "glass-software is installed with its entry" test -x "$P/bin/glass-software" -a -f "$P/share/applications/glass-software.desktop"
check "glass-print is installed with its entry" test -x "$P/bin/glass-print" -a -f "$P/share/applications/glass-print.desktop"
check "glass-claude is installed with its entry" test -x "$P/bin/glass-claude" -a -f "$P/share/applications/glass-claude.desktop"
check "the ISO Creator is installed with its entry" test -x "$P/bin/glass-iso-builder" -a -f "$P/share/applications/glass-iso-builder.desktop"
check "the ISO Creator finds what it builds from" test -f "$P/share/glass-desktop/kit/tools/iso/build-iso.sh" -a -f "$P/share/glass-desktop/kit/assets/boot/plymouth/nacre.script"
check "the installed ISO Creator passes its program checks" bash -c '"$0/bin/glass-iso-builder" --check | grep -q "\[ok\]   Nacre programs built" && "$0/bin/glass-iso-builder" --check | grep -q "\[ok\]   Build script found"' "$P"
check "glass-firewall is installed with its entry" test -x "$P/bin/glass-firewall" -a -f "$P/share/applications/glass-firewall.desktop"
check "glass-sound-studio is installed with its entry" test -x "$P/bin/glass-sound-studio" -a -f "$P/share/applications/glass-sound-studio.desktop"
check "glass-sync is installed with its entry" test -x "$P/bin/glass-sync" -a -f "$P/share/applications/glass-sync.desktop"
check "glass-ssh is installed with its entry" test -x "$P/bin/glass-ssh" -a -f "$P/share/applications/glass-ssh.desktop"
check "glass-remote is installed with its entry" test -x "$P/bin/glass-remote" -a -f "$P/share/applications/glass-remote.desktop"
check "glass-welcome is installed with its entry" test -x "$P/bin/glass-welcome" -a -f "$P/share/applications/glass-welcome.desktop"
check "glass-keyring is installed with its entry" test -x "$P/bin/glass-keyring" -a -f "$P/share/applications/glass-keyring.desktop"
check "glass-calc is installed with its entry" test -x "$P/bin/glass-calc" -a -f "$P/share/applications/glass-calc.desktop"
check "glass-clocks is installed with its entry" test -x "$P/bin/glass-clocks" -a -f "$P/share/applications/glass-clocks.desktop"
"$P/bin/glass-calendar" --help >"$T/chelp" 2>&1 && grep -q "glass-calendar" "$T/chelp" && ok "installed glass-calendar --help works" || bad "glass-calendar --help failed"
check "the Markdown Editor is offered for Markdown" grep -qx "Exec=$P/bin/glass-markdown %F" "$P/share/applications/glass-markdown.desktop"
"$P/bin/glass-markdown" --help >"$T/mhelp" 2>&1 && grep -q "glass-markdown" "$T/mhelp" && ok "installed glass-markdown --help works" || bad "glass-markdown --help failed"
check "Photos entry" grep -qx "Exec=$P/bin/glass-photos %f" "$P/share/applications/glass-photos.desktop"
"$P/bin/glass-photos" --help >"$T/phelp" 2>&1 && grep -q "glass-photos" "$T/phelp" && ok "installed glass-photos --help works" || bad "glass-photos --help failed"
"$P/bin/glass-files" --help >"$T/fhelp" 2>&1 && grep -q "glass-files" "$T/fhelp" && ok "installed glass-files --help works" || bad "glass-files --help failed"
if command -v desktop-file-validate >/dev/null; then check "desktop entry validates" desktop-file-validate "$P/share/applications/glass-desktop.desktop"; else echo "[SKIP] desktop-file-validate not installed"; fi

# the installed binary really starts (headless compositor, 1 second)
out="$("$P/bin/glass-session" --headless --seconds 1 --socket "glass-inst-$$" 2>&1)"; 
echo "$out" | grep -q "^WAYLAND_DISPLAY=glass-inst-$$" && ok "installed glass-session starts and listens: $(echo "$out" | head -1)" || bad "installed glass-session did not start: $out"
"$P/bin/glass-shell" --help >"$T/help" 2>&1 && grep -q "glass-shell:" "$T/help" && ok "installed glass-shell --help prints usage and exits" || bad "glass-shell --help misbehaved"

# upgrade in place
"$INSTALL" --prefix "$P" >"$T/out2" 2>&1 && ok "re-install (upgrade) succeeds" || bad "upgrade failed: $(cat "$T/out2")"
check "upgrade keeps the manifest at $N files" test "$(grep -c '^F ' "$P/share/glass-desktop/install-manifest.txt")" -eq "$N"

# uninstall removes exactly ours
"$INSTALL" --prefix "$P" --uninstall >"$T/out3" 2>&1 && ok "uninstall succeeds" || bad "uninstall failed: $(cat "$T/out3")"
check "our binaries and entries are gone" test ! -e "$P/bin/glass-clocks" -a ! -e "$P/share/applications/glass-clocks.desktop" -a ! -e "$P/bin/glass-calc" -a ! -e "$P/share/applications/glass-calc.desktop" -a ! -e "$P/bin/glass-keyring" -a ! -e "$P/share/applications/glass-keyring.desktop" -a ! -e "$P/bin/glass-welcome" -a ! -e "$P/share/applications/glass-welcome.desktop" -a ! -e "$P/bin/glass-remote" -a ! -e "$P/share/applications/glass-remote.desktop" -a ! -e "$P/bin/glass-ssh" -a ! -e "$P/share/applications/glass-ssh.desktop" -a ! -e "$P/bin/glass-sync" -a ! -e "$P/share/applications/glass-sync.desktop" -a ! -e "$P/bin/glass-sound-studio" -a ! -e "$P/share/applications/glass-sound-studio.desktop" -a ! -e "$P/bin/glass-firewall" -a ! -e "$P/share/applications/glass-firewall.desktop" -a ! -e "$P/bin/glass-iso-builder" -a ! -e "$P/share/applications/glass-iso-builder.desktop" -a ! -e "$P/bin/glass-installer" -a ! -e "$P/bin/glass-recovery" -a ! -e "$P/share/glass-desktop/kit" -a ! -e "$P/bin/glass-claude" -a ! -e "$P/share/applications/glass-claude.desktop" -a ! -e "$P/bin/glass-print" -a ! -e "$P/share/applications/glass-print.desktop" -a ! -e "$P/bin/glass-software" -a ! -e "$P/share/applications/glass-software.desktop" -a ! -e "$P/bin/glass-feedback" -a ! -e "$P/share/applications/glass-feedback.desktop" -a ! -e "$P/bin/glass-shell" -a ! -e "$P/bin/glass-session" -a ! -e "$P/bin/glass-files" -a ! -e "$P/bin/glass-photos" -a ! -e "$P/bin/glass-reader" -a ! -e "$P/share/applications/glass-reader.desktop" -a ! -e "$P/bin/glass-editor" -a ! -e "$P/share/applications/glass-editor.desktop" -a ! -e "$P/bin/glass-calendar" -a ! -e "$P/share/applications/glass-calendar.desktop" -a ! -e "$P/bin/glass-markdown" -a ! -e "$P/share/applications/glass-markdown.desktop" -a ! -e "$P/share/applications/glass-viewer.desktop" -a ! -e "$P/share/applications/glass-desktop.desktop" -a ! -e "$P/share/applications/glass-files.desktop" -a ! -e "$P/bin/glass-start" -a ! -e "$P/share/wayland-sessions"
check "unrelated files untouched" test "$(cat "$P/bin/unrelated")" = "keep me" -a -f "$P/share/applications/other.desktop"
check "directories we created are removed" test ! -e "$P/share/doc" -a ! -e "$P/share/glass-desktop"
check "directories that pre-existed are kept" test -d "$P/bin" -a -d "$P/share/applications"
"$INSTALL" --prefix "$P" --uninstall >"$T/out4" 2>&1 && grep -q "nothing to uninstall" "$T/out4" && ok "second uninstall is a harmless no-op" || bad "second uninstall: $(cat "$T/out4")"

# never overwrite foreign files
P2="$T/prefix2"; mkdir -p "$P2/bin"; echo "not yours" > "$P2/bin/glass-shell"
"$INSTALL" --prefix "$P2" >"$T/out5" 2>&1 && bad "install overwrote a foreign file" || ok "refuses to overwrite a file it does not own"
check "foreign file intact and nothing else created" test "$(cat "$P2/bin/glass-shell")" = "not yours" -a ! -e "$P2/share"

# guards
"$INSTALL" --prefix /usr >"$T/out6" 2>&1 && bad "accepted /usr" || { grep -q "refusing system prefix" "$T/out6" && ok "refuses /usr without --allow-system"; }
"$INSTALL" --prefix / >"$T/out7" 2>&1 && bad "accepted /" || ok "refuses /"
"$INSTALL" --prefix relative/dir >"$T/out8" 2>&1 && bad "accepted a relative prefix" || ok "refuses a relative prefix"
"$INSTALL" --prefix "$T/p3" --src "$T/empty" >"$T/out9" 2>&1 && bad "installed without binaries" || { grep -q "build first" "$T/out9" && ok "tells you to build first when binaries are missing"; }

# user data never touched
echo "settings now: $(cat "$HOME/.config/glass-desktop/settings.json" | head -c 200)"; check "settings file untouched" test "$(sha256sum "$HOME/.config/glass-desktop/settings.json" | cut -d' ' -f1)" = "$SETTINGS_SUM"
check "notes untouched" test "$(cat "$HOME/.local/share/glass-desktop/n.txt")" = "my note"
exit $fail
