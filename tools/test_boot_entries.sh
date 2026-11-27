#!/usr/bin/env bash
# Checks the "safe graphics" boot entry against copies of archiso's own menus. Writes only to a temporary directory.
set -u
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BASE=/usr/share/archiso/configs/baseline
[ -d "$BASE" ] || { echo "[SKIP] archiso is not installed"; exit 0; }
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
mkdir -p "$T/grub" "$T/syslinux"; cp "$BASE"/grub/*.cfg "$T/grub/"; cp "$BASE"/syslinux/*.cfg "$T/syslinux/"
. "$HERE/iso/boot-entries.sh"
add_safe_graphics "$T"/grub/*.cfg "$T"/syslinux/*.cfg
fail=0
ok()  { echo "[PASS] $*"; }
bad() { echo "[FAIL] $*"; fail=1; }
for f in "$T/grub/grub.cfg" "$T/syslinux/syslinux-linux.cfg"; do
  n=${f#"$T/"}
  [ "$(grep -c 'nomodeset' "$f")" = 1 ] && ok "$n: one entry boots with nomodeset" || bad "$n: $(grep -c nomodeset "$f") lines with nomodeset"
  grep -q 'safe graphics' "$f" && ok "$n: it is named safe graphics" || bad "$n: no name"
  # everything that was there still is, in order
  diff <(cat "$BASE/$n") "$f" | grep -q '^<' && bad "$n: original lines changed" || ok "$n: the original entries are untouched"
done
[ "$(grep -c '^menuentry ' "$T/grub/grub.cfg")" = "$(($(grep -c '^menuentry ' "$BASE/grub/grub.cfg") + 1))" ] && ok "grub has exactly one more entry" || bad "entry count"
add_safe_graphics "$T"/grub/grub.cfg
[ "$(grep -c nomodeset "$T/grub/grub.cfg")" = 1 ] && ok "running it twice adds nothing more" || bad "added twice"
if command -v grub-script-check >/dev/null; then grub-script-check "$T/grub/grub.cfg" && ok "grub accepts the menu" || bad "grub rejects the menu"; fi
sed -n '/safe graphics/,+6p' "$T/grub/grub.cfg"
sed -n '/glass-safe/,+6p' "$T/syslinux/syslinux-linux.cfg"
exit $fail
