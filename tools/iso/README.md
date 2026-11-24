# Glass OS ISO

`glass-iso-builder` (the app) builds a bootable **Glass OS** image: a live Arch Linux system that starts the Glass desktop
with the graphical installer open (`glass-installer`), for BIOS and UEFI.

## Build it with the app
1. `cargo build --release`
2. `target/release/glass-iso-builder` (or "ISO Builder" in the Glass launcher). It checks your machine, asks for the
   administrator password (or uses the system dialog) and shows progress. The ISO appears in `build/iso/out/`.
3. "Try in a VM" starts it in QEMU with a blank 24 GB disk so you can run the installer safely.

Needs an Arch Linux host with `archiso` (`sudo pacman -S archiso libisoburn squashfs-tools dosfstools mtools`).

## Or from a terminal
`tools/iso/build-iso.sh [--name NAME] [--extra-packages "pkg ..."] [--serial] [--out DIR]`

## What is on the ISO
Arch base + Mesa/Vulkan/Xwayland/NetworkManager/PipeWire, the Glass desktop (session, shell, Files, installer) and the
installer's tools. Auto-login as `live` on tty1 starts Glass with the installer; tty2+ are plain consoles.

## Test it automatically
`tools/iso/vmtest.py build/iso/out/glass-os-*.iso --out vmtest-out` boots the ISO in QEMU (UEFI, KVM), drives the
installer with the keyboard, reboots into the installed system and checks that Glass starts. Needs a build made with `--serial`.
