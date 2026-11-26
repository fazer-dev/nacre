#!/usr/bin/env bash
# A throwaway UEFI virtual machine for trying the Glass ISO and its installer. Nothing outside the VM folder is touched.
#   tools/glass-vm.sh new  [ISO]   create a fresh VM (new disk, new UEFI vars) and boot the ISO in a window
#   tools/glass-vm.sh run          boot the installed system from the VM's disk (after installing)
#   tools/glass-vm.sh iso  [ISO]   boot the ISO again with the existing disk (retry the installer without wiping)
#   tools/glass-vm.sh reset        delete the VM's disk and settings
# VM folder: ~/VMs/glass-test (override GLASS_VM_DIR). Disk 40 GB (grows as used), 8 GB RAM, 6 cores. Window: click to grab the
# mouse, Ctrl+Alt+G to release it.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VM="${GLASS_VM_DIR:-$HOME/VMs/glass-test}"
FW=/usr/share/edk2/x64
cmd="${1:-run}"; ISO="${2:-$(ls -t "$ROOT"/build/iso/out/*.iso 2>/dev/null | head -1)}"
boot_iso() { [ -f "$ISO" ] || { echo "no ISO found; build one: tools/iso/build-iso.sh" >&2; exit 1; }; echo "ISO: $ISO"; ISO_ARGS=(-drive "file=$ISO,media=cdrom,readonly=on,if=none,id=cd" -device ide-cd,drive=cd,bootindex=0); }
case "$cmd" in
  reset) rm -rf "$VM"; echo "removed $VM"; exit 0 ;;
  new) mkdir -p "$VM"; rm -f "$VM/disk.qcow2"; qemu-img create -f qcow2 "$VM/disk.qcow2" 40G >/dev/null; cp "$FW/OVMF_VARS.4m.fd" "$VM/vars.fd"; boot_iso ;;
  iso) [ -f "$VM/disk.qcow2" ] || { echo "no VM yet: tools/glass-vm.sh new" >&2; exit 1; }; boot_iso ;;
  run) [ -f "$VM/disk.qcow2" ] || { echo "no VM yet: tools/glass-vm.sh new" >&2; exit 1; }; ISO_ARGS=() ;;
  *) echo "usage: $0 new|run|iso|reset" >&2; exit 1 ;;
esac
# GLASS_VM_GL=0: no 3D acceleration (use it if the window stays black)
if [ "${GLASS_VM_GL:-1}" = 0 ]; then GFX_ARGS=(-device virtio-vga -display gtk,zoom-to-fit=on); else GFX_ARGS=(-device virtio-vga-gl -display gtk,gl=on,zoom-to-fit=on); fi
exec qemu-system-x86_64 -name glass-test -enable-kvm -cpu host -smp 6 -m 8G -machine q35 \
  -drive "if=pflash,format=raw,readonly=on,file=$FW/OVMF_CODE.4m.fd" -drive "if=pflash,format=raw,file=$VM/vars.fd" \
  -drive "file=$VM/disk.qcow2,if=virtio,format=qcow2" "${ISO_ARGS[@]}" \
  "${GFX_ARGS[@]}" -device qemu-xhci -device usb-tablet -device usb-kbd \
  -monitor "unix:$VM/monitor.sock,server,nowait" \
  -audiodev pa,id=snd -device intel-hda -device hda-duplex,audiodev=snd -nic user,model=virtio-net-pci
