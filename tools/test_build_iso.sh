#!/usr/bin/env bash
# Tests tools/iso/build-iso.sh without building anything: a stand-in for mkarchiso looks over the profile that would be
# built. Nothing is downloaded and the real system is not touched.
# Needs: archiso (its baseline profile), zstd, and a release build (cargo build --release).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
pass=0; ok() { pass=$((pass + 1)); echo "ok  $*"; }
[ -d /usr/share/archiso/configs/baseline ] || { echo "skipped: archiso is not installed"; exit 0; }
mkdir -p "$T/bin"
cat > "$T/bin/mkarchiso" <<'FAKE'
#!/usr/bin/env bash
# stand-in (it understands --map-auto, so the build script runs without root)
while [ $# -gt 1 ]; do case "$1" in -w) w="$2"; shift 2 ;; -o) o="$2"; shift 2 ;; *) shift ;; esac; done
mkdir -p "$o"; : > "$o/test.iso"; echo "$1" > "$o/profile-path"
FAKE
chmod +x "$T/bin/mkarchiso"
build() { # name, options...
  local n="$1"; shift
  PATH="$T/bin:$PATH" bash "$HERE/tools/iso/build-iso.sh" --out "$T/$n/out" --work "$T/$n/work" "$@" > "$T/$n.log" 2>&1 || { cat "$T/$n.log"; fail "$n did not build"; }
  P="$T/$n/work/profile"; A="$P/airootfs"
}
complete() {
  local missing=0 f
  while read -r f; do [ -e "$A/$f" ] || { echo "  not on the medium: $f"; missing=1; }; done < "$A/usr/share/glass-installer/glass-files.txt"
  [ "$missing" -eq 0 ] || fail "$1: the installer would copy files that are not there"
  while read -r f; do [ -e "$A$f" ] || { echo "  no such file: $f"; missing=1; }; done < <(sed -n 's/^  \["\([^"]*\)"\]=.*/\1/p' "$P/profiledef.sh")
  [ "$missing" -eq 0 ] || fail "$1: permissions are set for files that are not there"
}

build live
complete live
ok "a live image holds everything the installer copies"
for f in usr/local/bin/glass-session usr/local/bin/glass-recovery usr/local/bin/glass-iso-builder usr/local/bin/glass-firewall usr/local/bin/glass-sound-studio etc/initcpio/hooks/nacre-recovery usr/share/plymouth/themes/nacre/nacre.script etc/systemd/system/nacre-setup.service etc/pacman.d/mirrorlist; do [ -e "$A/$f" ] || fail "missing $f"; done
grep -q 'nacre-recovery plymouth archiso' "$A/etc/mkinitcpio.conf.d/archiso.conf" || fail "the medium's start-up image"
[ -L "$A/etc/systemd/system/multi-user.target.wants/nacre-pacman-init.service" ] || fail "package keys are not prepared at start"
ok "boot, recovery, apps, mirrors and package keys are on it"
cat "$P"/grub/*.cfg "$P"/syslinux/*.cfg > "$T/menus"
grep -q 'quiet splash' "$T/menus" && grep -q 'safe graphics' "$T/menus" && grep -q 'Nacre (live and installer)' "$T/menus" && ! grep -qE '(menuentry|MENU LABEL).*Arch Linux' "$T/menus" || fail "boot menu"
! grep -q 'nacre.mode=flash' "$T/menus" || fail "a live image must not start the flash writer"
grep -qx 'archiso' "$A/usr/share/glass-installer/packages-target.txt" || fail "new systems get the ISO Creator's tools"
[ -f "$A/usr/share/glass-desktop/kit/tools/iso/build-iso.sh" ] && [ -L "$A/usr/share/glass-desktop/kit/assets/wallpapers" ] || fail "the ISO Creator's kit"
[ ! -e "$A/usr/share/nacre/preset.json" ] && [ ! -e "$A/usr/share/nacre/pacman-install.conf" ] || fail "defaults appeared from nowhere"
ok "the live boot menu, package list and kit are right"

# the image made from the kit on an installed system
KIT="$A/usr/share/glass-desktop/kit"; cp -a "$A/usr/share/glass-desktop" "$T/installed"
rm "$T/installed/kit/assets/wallpapers"; ln -s ../../wallpapers "$T/installed/kit/assets/wallpapers"
PATH="$T/bin:$PATH" bash "$T/installed/kit/tools/iso/build-iso.sh" --src "$A/usr/local/bin" --out "$T/kit/out" --work "$T/kit/work" > "$T/kit.log" 2>&1 || { cat "$T/kit.log"; fail "building from the kit"; }
P="$T/kit/work/profile"; A="$P/airootfs"; complete kit
ok "an installed Nacre can build images from what it carries"

# a flash image with the maker's choices, package files and files to copy
mkdir -p "$T/recipe/skel/Documents" "$T/recipe/root/etc" "$T/pkgs" "$T/pkgsrc/usr/share/nacre-test"
echo '{"timezone":"Asia/Tokyo","extra_packages":["htop"]}' > "$T/recipe/preset.json"
printf 'base\nlinux\nhtop-marker\n' > "$T/recipe/packages-target.txt"
echo hello > "$T/recipe/skel/Documents/welcome.txt"; echo x > "$T/recipe/root/etc/maker.conf"
printf 'pkgname = nacre-test\npkgbase = nacre-test\npkgver = 1-1\npkgdesc = test\narch = any\nsize = 1\n' > "$T/pkgsrc/.PKGINFO"
echo data > "$T/pkgsrc/usr/share/nacre-test/data"
(cd "$T/pkgsrc" && tar --zstd -cf "$T/pkgs/nacre-test-1-1-any.pkg.tar.zst" .PKGINFO usr)
build flash --type flash --serial --name my-image --recipe "$T/recipe" --pkg-dir "$T/pkgs"
complete flash
cat "$P"/grub/*.cfg "$P"/syslinux/*.cfg > "$T/menus"
grep -q 'nacre.mode=flash' "$T/menus" && grep -q 'console=ttyS0' "$T/menus" && grep -q 'write to this computer' "$T/menus" || fail "flash boot menu"
grep -q 'iso_name="my-image"' "$P/profiledef.sh" || fail "image name"
grep -q Asia/Tokyo "$A/usr/share/nacre/preset.json" || fail "the defaults"
grep -qx 'htop-marker' "$A/usr/share/glass-installer/packages-target.txt" && grep -qx 'nacre-test' "$A/usr/share/glass-installer/packages-target.txt" || fail "the package list"
[ -f "$A/usr/share/nacre/preset/skel/Documents/welcome.txt" ] && [ -f "$A/usr/share/nacre/preset/root/etc/maker.conf" ] || fail "the maker's files"
[ -f "$A/usr/share/nacre/local/nacre-test-1-1-any.pkg.tar.zst" ] && grep -q '\[nacre-local\]' "$A/usr/share/nacre/pacman-install.conf" && grep -q '\[extra\]' "$A/usr/share/nacre/pacman-install.conf" || fail "the package files"
tar -xOf "$A/usr/share/nacre/local/nacre-local.db.tar.gz" nacre-test-1-1/desc | grep -q nacre-test || fail "the local repository"
ok "a flash image carries the defaults, packages and files"

# every package an install or a medium can ask for still exists (when this computer has package lists to ask)
if pacman -Si base >/dev/null 2>&1; then
  missing=""
  for p in $("$HERE/target/release/glass-installer" --offline-packages) $(sed 's/#.*//' "$HERE/tools/iso/packages.x86_64"); do
    pacman -Si "$p" >/dev/null 2>&1 || missing="$missing $p"
  done
  [ -z "$missing" ] || fail "not in the Arch repositories:$missing"
  ok "every package that can be asked for exists"
fi

# what must be refused
for bad in "--type disk" "--name Bad_Name" "--recipe $T/nothing" "--aur bad;name"; do
  # shellcheck disable=SC2086
  if PATH="$T/bin:$PATH" bash "$HERE/tools/iso/build-iso.sh" --out "$T/bad/out" --work "$T/bad/work" $bad >/dev/null 2>&1; then fail "accepted $bad"; fi
done
ok "bad options are refused"
echo "build-iso: $pass checks passed"
