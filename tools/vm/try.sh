#!/usr/bin/env bash
# Try a Nacre image in a virtual machine window. The virtual disk is kept, so after installing the same command starts
# the installed system. Nothing on this computer's own disks is touched.
#   tools/vm/try.sh [live|flash]     the newest image in build/iso/release (default: live)
#   tools/vm/try.sh live --fresh     throw the virtual disk away and start over
#   tools/vm/try.sh path/to.iso      another image
# Needs qemu-desktop, edk2-ovmf and KVM. Click into the window to type; Ctrl+Alt+G takes or releases the keyboard and
# mouse (take them so the Super key reaches Nacre). Hold Esc as the installed system starts for recovery.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
die() { echo "try.sh: $*" >&2; exit 1; }
WHICH=live; FRESH=0
for a in "$@"; do
  case "$a" in
    --fresh) FRESH=1 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    live|flash|*.iso) WHICH="$a" ;;
    *) die "unknown option: $a" ;;
  esac
done
case "$WHICH" in
  live) ISO="$(ls -t "$ROOT"/build/iso/release/nacre-[0-9]*.iso 2>/dev/null | head -1)" || true; NAME=live ;;
  flash) ISO="$(ls -t "$ROOT"/build/iso/release/nacre-flash-*.iso 2>/dev/null | head -1)" || true; NAME=flash ;;
  *) ISO="$WHICH"; NAME="$(basename "$WHICH" .iso)" ;;
esac
[ -n "${ISO:-}" ] && [ -f "$ISO" ] || die "no image found - build one with the ISO Creator or tools/iso/build-iso.sh"
command -v qemu-system-x86_64 >/dev/null || die "qemu-system-x86_64 is not installed"
CODE=/usr/share/edk2/x64/OVMF_CODE.4m.fd
[ -f "$CODE" ] || die "UEFI firmware not found (package edk2-ovmf)"

DIR="$ROOT/build/vm"; mkdir -p "$DIR"
DISK="$DIR/$NAME.qcow2"; VARS="$DIR/$NAME.vars.fd"
[ "$FRESH" -eq 0 ] || rm -f "$DISK" "$VARS"
[ -f "$DISK" ] || qemu-img create -q -f qcow2 "$DISK" 32G
[ -f "$VARS" ] || cp /usr/share/edk2/x64/OVMF_VARS.4m.fd "$VARS"
ACCEL=(); [ -w /dev/kvm ] && ACCEL=(-enable-kvm -cpu host)

echo "image: $ISO"
echo "disk:  $DISK (delete it, or use --fresh, to start over)"
# the disk comes first in the start order: while it is empty the machine goes on to the image
exec qemu-system-x86_64 -name "Nacre ($NAME)" -machine q35 -m 4096 -smp 4 "${ACCEL[@]}" \
  -drive "if=pflash,format=raw,readonly=on,file=$CODE" -drive "if=pflash,format=raw,file=$VARS" \
  -drive "file=$DISK,if=none,id=hd,format=qcow2" -device virtio-blk-pci,drive=hd,bootindex=0 \
  -drive "file=$ISO,media=cdrom,if=none,id=cd,readonly=on" -device ide-cd,drive=cd,bootindex=1 \
  -device virtio-vga -display "${NACRE_VM_DISPLAY:-gtk}" -device qemu-xhci -device usb-kbd -device usb-tablet \
  -nic user,model=virtio-net-pci ${NACRE_VM_ARGS:-}
